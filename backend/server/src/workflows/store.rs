//! A project row serializes claims. Never hold its lock during an agent turn.
use super::state::{Assignment, Kind, Status, overall};
use crate::{App, Budget, Error, Project, Result, Settings};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection, Postgres, Transaction, types::Json};
use uuid::Uuid;

#[derive(Clone, Debug, FromRow, Serialize)]
pub(super) struct Workflow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub instruction: String,
    pub status: Status,
    pub source_revision: String,
    pub base: String,
    pub head: String,
    pub turns: i32,
    #[sqlx(json)]
    pub budget: Budget,
    #[sqlx(json)]
    pub stages: Vec<Assignment>,
    #[sqlx(json)]
    pub settings: Settings,
    #[serde(skip)]
    pub targets: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(super) async fn lock(app: &App, project: Uuid) -> Result<Transaction<'static, Postgres>> {
    let mut tx = app.db.begin().await?;
    sqlx::query("SELECT id FROM workspace.project WHERE id=$1 AND account_id=$2 FOR UPDATE")
        .bind(project)
        .bind(app.account_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::not_found("Unknown project."))?;
    Ok(tx)
}

pub(super) async fn latest(
    db: &mut PgConnection,
    account: Uuid,
    project: Uuid,
) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM planning.workflow WHERE account_id=$1 AND project_id=$2
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(account)
    .bind(project)
    .fetch_optional(db)
    .await?)
}

/// Read the projection and the latest attempt of each stage from a single database snapshot.
pub(super) async fn list(
    db: &mut PgConnection,
    account: Uuid,
    project: Uuid,
    id: Option<Uuid>,
) -> Result<Vec<Workflow>> {
    let mut rows = sqlx::query_as::<_, Workflow>(
        "SELECT w.*, w.settings->'budget' AS budget,
            (SELECT jsonb_agg(s) FROM (
                SELECT DISTINCT ON (stage) * FROM planning.stage WHERE workflow_id=w.id
                ORDER BY stage, attempt DESC
            ) s) AS stages
         FROM planning.workflow w WHERE account_id=$1 AND project_id=$2 AND ($3::uuid IS NULL OR id=$3)
         ORDER BY created_at DESC, id DESC",
    )
    .bind(account)
    .bind(project)
    .bind(id)
    .fetch_all(db)
    .await?;
    for row in &mut rows {
        row.stages.sort_by_key(|s| s.stage as usize);
        if row.stages.iter().map(|s| s.stage).ne(Kind::ALL) {
            return Err(Error::internal("Incomplete workflow assignments."));
        }
    }
    Ok(rows)
}

pub(super) async fn load(
    db: &mut PgConnection,
    account: Uuid,
    project: Uuid,
    workflow: Uuid,
) -> Result<Workflow> {
    list(db, account, project, Some(workflow))
        .await?
        .pop()
        .ok_or_else(|| Error::not_found("Unknown workflow."))
}

pub(super) async fn event(
    db: &mut PgConnection,
    assignment: Uuid,
    kind: &str,
    detail: impl Serialize,
) -> Result<()> {
    sqlx::query("INSERT INTO planning.event(stage_id,kind,detail) VALUES($1,$2,$3)")
        .bind(assignment)
        .bind(kind)
        .bind(Json(detail))
        .execute(db)
        .await?;
    Ok(())
}

impl Workflow {
    pub fn new(app: &App, product: &Project, instruction: String) -> Result<Self> {
        let now = Utc::now();
        let base = product.repo.head()?;
        let settings = &product.settings;
        let targets: Vec<_> = app
            .targets
            .iter()
            .filter(|t| settings.targets.contains(&t.id))
            .collect();
        Ok(Self {
            id: Uuid::now_v7(),
            project_id: product.id,
            instruction,
            status: Status::Waiting,
            source_revision: product.repo.source_head()?.unwrap_or_default(),
            base: base.clone(),
            head: base,
            turns: 0,
            settings: settings.clone(),
            targets: serde_json::to_value(targets)?,
            budget: settings.budget.clone(),
            stages: Kind::ALL.into_iter().map(Assignment::new).collect(),
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn insert(
        &mut self,
        db: &mut PgConnection,
        account: Uuid,
        request: Option<Uuid>,
    ) -> Result<()> {
        self.created_at = sqlx::query_scalar(
            "INSERT INTO planning.workflow
                (id,account_id,project_id,request_id,instruction,settings,targets,source_revision,base,head,status,created_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9,$10,clock_timestamp()) RETURNING created_at",
        )
        .bind(self.id)
        .bind(account)
        .bind(self.project_id)
        .bind(request)
        .bind(&self.instruction)
        .bind(Json(&self.settings))
        .bind(&self.targets)
        .bind(&self.source_revision)
        .bind(&self.base)
        .bind(self.status)
        .fetch_one(db)
        .await?;
        Ok(())
    }

    pub fn assignment(&self, kind: Kind) -> &Assignment {
        &self.stages[kind as usize]
    }

    pub fn running(&mut self, id: Uuid) -> Option<&mut Assignment> {
        self.stages
            .iter_mut()
            .find(|s| s.id == id && s.status == Status::Running)
    }

    /// Persist all six assignments on transitions and one assignment on streaming events.
    pub async fn save(&mut self, db: &mut PgConnection, only: Option<Uuid>) -> Result<()> {
        self.status = overall(&self.stages);
        self.updated_at = sqlx::query_scalar(
            "UPDATE planning.workflow SET status=$2,head=$3,turns=$4,updated_at=clock_timestamp()
             WHERE id=$1 RETURNING updated_at",
        )
        .bind(self.id)
        .bind(self.status)
        .bind(&self.head)
        .bind(self.turns)
        .fetch_one(&mut *db)
        .await?;
        for item in self
            .stages
            .iter()
            .filter(|s| only.is_none_or(|id| id == s.id))
        {
            sqlx::query(
                "INSERT INTO planning.stage
                    (id,workflow_id,stage,attempt,run_id,status,instruction,base,revision,allowance,
                     spent,completed,total,message,gaps,active_turns,pending_write)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)
                 ON CONFLICT (id) DO UPDATE SET
                    run_id=$5,status=$6,instruction=$7,base=$8,revision=$9,allowance=$10,
                    spent=$11,completed=$12,total=$13,message=$14,gaps=$15,active_turns=$16,
                    pending_write=$17,updated_at=clock_timestamp()",
            )
            .bind(item.id)
            .bind(self.id)
            .bind(item.stage)
            .bind(item.attempt)
            .bind(item.run_id)
            .bind(item.status)
            .bind(&item.instruction)
            .bind(&item.base)
            .bind(&item.revision)
            .bind(item.allowance)
            .bind(item.spent)
            .bind(item.completed)
            .bind(item.total)
            .bind(&item.message)
            .bind(&item.gaps)
            .bind(&item.active_turns)
            .bind(&item.pending_write)
            .execute(&mut *db)
            .await?;
        }
        Ok(())
    }
}
