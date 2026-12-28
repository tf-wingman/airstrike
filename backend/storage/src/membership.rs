use crate::{Command, Error, Result, Scope, Tx};
use airstrike_model::{Access, Member};
use serde_json::json;
use sqlx::types::Json;
use uuid::Uuid;

impl Scope {
    async fn members_in(&self, tx: &mut Tx) -> Result<Vec<Member>> {
        let rows = sqlx::query_scalar::<_, Json<Member>>(
            "SELECT jsonb_build_object('id', p.id, 'name', p.display_name, 'access', m.role)
             FROM access.principal_in_target m JOIN access.principal p ON p.id=m.principal_id
             WHERE m.target_id=$1 AND m.deleted_at IS NULL ORDER BY p.display_name, p.id",
        )
        .bind(self.target)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows.into_iter().map(|Json(row)| row).collect())
    }

    pub async fn members(&self) -> Result<Vec<Member>> {
        let (mut tx, _) = self.read_as(Access::Owner).await?;
        let members = self.members_in(&mut tx).await?;
        tx.commit().await?;
        Ok(members)
    }

    /// Change a provisioned principal's Target membership. A missing access
    /// value revokes the membership while preserving history and audit links.
    pub async fn change_membership(
        &self,
        cmd: &Command,
        principal: Uuid,
        access: Option<Access>,
    ) -> Result<Vec<Member>> {
        let (mut tx, _) = self.write_as(Access::Owner, false).await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        let mut members = self.members_in(&mut tx).await?;
        let previous = members.iter().find(|m| m.id == principal).map(|m| m.access);
        if previous.is_none() && access.is_none() {
            return Err(Error::NotFound);
        }
        if previous == Some(Access::Owner)
            && access != Some(Access::Owner)
            && !members
                .iter()
                .any(|m| m.access == Access::Owner && m.id != principal)
        {
            return Err(Error::Conflict("A Target requires an active owner".into()));
        }
        self.event(
            &mut tx,
            "membership.changed",
            None,
            json!({"principal_id":principal, "previous":previous, "access":access}),
        )
        .await?;

        let change = sqlx::query("SELECT access.change_membership($1,$2)")
            .bind(principal)
            .bind(access.map(|role| role.to_string()));
        if principal == self.actor {
            // Once an owner leaves, RLS no longer permits recording the response.
            // Prepare it before the final membership change in this transaction.
            members.retain_mut(|m| {
                if m.id != principal {
                    return true;
                }
                if let Some(role) = access {
                    m.access = role;
                }
                access.is_some()
            });
            cmd.complete(&mut tx, self.actor, Some(self.target), &members)
                .await?;
            change.execute(&mut *tx).await?;
            tx.commit().await?;
            Ok(members)
        } else {
            change.execute(&mut *tx).await?;
            let updated = self.members_in(&mut tx).await?;
            self.finish(tx, Some(cmd), updated).await
        }
    }
}
