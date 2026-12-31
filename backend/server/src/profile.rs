//! Per-user agent gates. These settings cannot schedule a test or accept a design.
use crate::{App, Error, Result};
use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::collections::BTreeMap;

pub(crate) const STAGES: [&str; 6] = [
    "understand",
    "inspect",
    "scope",
    "describe",
    "implement",
    "maintain",
];
const THEMES: [&str; 6] = [
    "material-light",
    "material-dark",
    "monokai-light",
    "monokai-dark",
    "solarized-light",
    "solarized-dark",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub user: String,
    pub theme: String,
    pub workflow: BTreeMap<String, bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Changes {
    theme: Option<String>,
    workflow: Option<BTreeMap<String, bool>>,
}

impl Changes {
    fn validate(&self) -> Result<()> {
        if self
            .theme
            .as_ref()
            .is_some_and(|name| !THEMES.contains(&name.as_str()))
        {
            return Err(Error::bad("Select an available theme."));
        }
        if self
            .workflow
            .as_ref()
            .is_some_and(|map| map.keys().any(|key| !STAGES.contains(&key.as_str())))
        {
            return Err(Error::bad("Unknown workflow stage."));
        }
        Ok(())
    }
}

fn from_row(row: sqlx::postgres::PgRow) -> Result<Profile> {
    let mut workflow = BTreeMap::new();
    for key in STAGES {
        workflow.insert(key.to_owned(), row.try_get(key)?);
    }
    Ok(Profile {
        user: row.try_get("name")?,
        theme: row.try_get("theme")?,
        workflow,
    })
}

impl App {
    pub async fn profile(&self) -> Result<Profile> {
        from_row(
            sqlx::query("SELECT * FROM workspace.account WHERE id=$1")
                .bind(self.account_id)
                .fetch_one(&self.db)
                .await?,
        )
    }
}

pub(crate) async fn get_profile(State(app): State<App>) -> Result<Json<Profile>> {
    Ok(Json(app.profile().await?))
}

pub(crate) async fn update(
    State(app): State<App>,
    Json(changes): Json<Changes>,
) -> Result<Json<Profile>> {
    changes.validate()?;
    let mut query = sqlx::query(
        "UPDATE workspace.account SET theme=coalesce($2,theme),
        understand=coalesce($3,understand), inspect=coalesce($4,inspect),
        scope=coalesce($5,scope), describe=coalesce($6,describe), implement=coalesce($7,implement),
        maintain=coalesce($8,maintain), updated_at=now() WHERE id=$1 RETURNING *",
    )
    .bind(app.account_id)
    .bind(changes.theme);
    for key in STAGES {
        query = query.bind(changes.workflow.as_ref().and_then(|m| m.get(key).copied()));
    }
    Ok(Json(from_row(query.fetch_one(&app.db).await?)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_cannot_grant_permissions_or_start_work() {
        for invalid in [
            r#"{"user":"another"}"#,
            r#"{"workflow":{"run":true}}"#,
            r#"{"theme":"remote"}"#,
        ] {
            assert!(
                serde_json::from_str::<Changes>(invalid)
                    .map_or(true, |patch| patch.validate().is_err())
            );
        }
        assert!(
            serde_json::from_str::<Changes>(r#"{"workflow":{"describe":false}}"#)
                .unwrap()
                .validate()
                .is_ok()
        );
    }
}
