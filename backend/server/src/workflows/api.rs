//! The only controls here start or interrupt an agent assignment. Running tests
//! and accepting a release design have separate endpoints and separate authority.
use super::{
    checkpoints,
    proposal::{self, ASSESSMENT, EXISTING, MAINTENANCE, PLAN, SOFTWARE},
    state::{self, Gates, Kind, Status},
    store::{self, Workflow},
    worker,
};
use crate::{App, Error, Profile, Result, Settings};
use airstrike_discovery::redact;
use airstrike_repo::Repo;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/projects/{id}/plan", get(plan))
        .route("/api/projects/{id}/workflows", get(list).post(create))
        .route("/api/projects/{id}/workflows/{wid}", get(detail))
        .route("/api/projects/{id}/workflows/{wid}/control", post(control))
}

#[derive(Deserialize)]
struct Revision {
    revision: Option<String>,
}

#[derive(Serialize)]
struct Snapshot {
    revision: String,
    inventory: Option<airstrike_discovery::Inventory>,
    assessment: Option<airstrike_assessment::Assessment>,
    existing: Option<airstrike_assessment::Existing>,
    scope: Option<airstrike_planner::Plan>,
    maintenance: Option<airstrike_maintenance::impact::Review>,
}

fn snapshot(repo: &Repo, revision: Option<String>) -> Result<Snapshot> {
    let revision = match revision.filter(|r| !r.is_empty()) {
        Some(sha) => sha,
        None => repo.head()?,
    };
    let files = repo.list(&revision, "")?;
    fn read<T: serde::de::DeserializeOwned>(
        repo: &Repo,
        revision: &str,
        files: &[String],
        path: &str,
    ) -> Result<Option<T>> {
        if files.iter().any(|file| file == path) {
            serde_json::from_slice(&repo.read(revision, path)?)
                .map(Some)
                .map_err(|_| Error::bad(format!("Invalid record at {path}.")))
        } else {
            Ok(None)
        }
    }
    let data = Snapshot {
        inventory: read(repo, &revision, &files, SOFTWARE)?,
        assessment: read(repo, &revision, &files, ASSESSMENT)?,
        existing: read(repo, &revision, &files, EXISTING)?,
        scope: read(repo, &revision, &files, PLAN)?,
        maintenance: read(repo, &revision, &files, MAINTENANCE)?,
        revision,
    };
    for (path, version) in [
        (SOFTWARE, data.inventory.as_ref().map(|r| r.version)),
        (EXISTING, data.existing.as_ref().map(|r| r.schema_version)),
        (
            ASSESSMENT,
            data.assessment.as_ref().map(|r| r.schema_version),
        ),
        (PLAN, data.scope.as_ref().map(|r| r.schema_version)),
        (
            MAINTENANCE,
            data.maintenance.as_ref().map(|r| r.schema_version),
        ),
    ] {
        if version.is_some_and(|n| n != 1) {
            return Err(Error::bad(format!("Unsupported record version at {path}.")));
        }
    }
    Ok(data)
}

async fn plan(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Query(query): Query<Revision>,
) -> Result<Json<Snapshot>> {
    let product = app.project(project).await?;
    let value =
        tokio::task::spawn_blocking(move || snapshot(&product.repo, query.revision)).await??;
    Ok(Json(value))
}

async fn list(State(app): State<App>, Path(project): Path<Uuid>) -> Result<Json<Vec<Workflow>>> {
    let mut db = app.db.acquire().await?;
    // Preserve access to prior work even if a checkout is temporarily unavailable.
    sqlx::query("SELECT id FROM workspace.project WHERE id=$1 AND account_id=$2")
        .bind(project)
        .bind(app.account_id)
        .fetch_one(&mut *db)
        .await?;
    Ok(Json(
        store::list(&mut db, app.account_id, project, None).await?,
    ))
}

async fn detail(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Workflow>> {
    let mut db = app.db.acquire().await?;
    Ok(Json(
        store::load(&mut db, app.account_id, project, id).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    request_id: Option<Uuid>,
    #[serde(default)]
    instruction: String,
}

fn check_instruction(text: &str) -> Result<()> {
    if text.contains('\0') || text.len() > 16_384 {
        return Err(Error::bad("Use a text instruction up to 16 KiB."));
    }
    if redact(text) != text {
        return Err(Error::bad("Remove credentials from the instruction."));
    }
    Ok(())
}

impl Workflow {
    async fn validate_settings(&self, db: &mut PgConnection) -> Result<()> {
        let row = sqlx::query("SELECT * FROM workspace.project WHERE id=$1")
            .bind(self.project_id)
            .fetch_one(db)
            .await?;
        if Settings::from_row(&row)? != self.settings {
            return Err(Error::conflict(
                "The project settings changed. Start a new assessment.",
            ));
        }
        Ok(())
    }

    /// Revalidate the effective permissions while the project row is locked.
    pub(super) async fn authorize(
        &self,
        db: &mut PgConnection,
        repo: &Repo,
        maintenance: bool,
    ) -> Result<()> {
        self.validate_settings(db).await?;
        if maintenance {
            // An execution retry can commit a new report before its notification
            // reaches this workflow. Never read or publish under the old approval.
            let current: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                     SELECT FROM execution.report p JOIN planning.event e
                       ON e.stage_id=$1 AND e.kind='report_assigned'
                       AND e.detail->>'report_id'=p.id::text
                     WHERE p.run_id=r.id AND p.generation=r.generation)
                 FROM execution.run r WHERE r.id=$2 AND r.project_id=$3 FOR SHARE",
            )
            .bind(self.assignment(Kind::Implement).id)
            .bind(self.assignment(Kind::Maintain).run_id)
            .bind(self.project_id)
            .fetch_one(db)
            .await?;
            if !current {
                return Err(Error::conflict(
                    "The run report changed. Review the new report.",
                ));
            }
        } else if repo.source_head()?.unwrap_or_default() != self.source_revision {
            return Err(Error::conflict(
                "The product revision changed. Start a new assessment.",
            ));
        }
        Ok(())
    }

    fn stop(&mut self, kind: Kind, stage: Option<&airstrike_harness::Stage>, message: &str) {
        let assignment = &mut self.stages[kind as usize];
        if let Some(stage) = stage {
            let spent = stage.spent() as i32;
            self.turns += spent - assignment.spent;
            assignment.spent = spent;
        }
        assignment.finish(Status::Stopped, message);
    }

    pub(super) async fn dispatch(
        &mut self,
        db: &mut PgConnection,
        profile: &Profile,
        approved: Option<Kind>,
    ) -> Result<Vec<Uuid>> {
        self.attach_report(db).await?;
        let ids = Gates {
            automatic: &profile.workflow,
            approved,
            head: &self.head,
            max_turns: self.budget.max_agent_turns as i32,
            used: self.turns,
            parallel: self.budget.parallel,
            inspect_tests: self.settings.inspect_tests,
        }
        .dispatch(&mut self.stages);
        if approved.is_some_and(|kind| !ids.contains(&self.assignment(kind).id)) {
            return Err(Error::conflict(
                "This stage cannot start yet. Check its inputs and available workers.",
            ));
        }
        self.save(db, None).await?;
        for assignment in self.stages.iter().filter(|s| ids.contains(&s.id)) {
            store::event(db,assignment.id,"assigned", json!({
                "revision":assignment.base, "source_revision":self.source_revision,
                "input_paths":proposal::inputs(assignment.stage), "turn_limit":assignment.allowance,
                "automatic":approved!=Some(assignment.stage),
                "catalog_version":airstrike_methods::VERSION,
                "model": airstrike_codex::MODEL, "effort":airstrike_codex::EFFORT,
            })).await?;
        }
        Ok(ids)
    }

    pub(super) async fn reopen(
        &mut self,
        db: &mut PgConnection,
        profile: &Profile,
        kind: Kind,
        instruction: &str,
    ) -> Result<Vec<Uuid>> {
        let previous = self.assignment(kind);
        let writer_retry = (kind == Kind::Implement
            && (previous.status != Status::Completed || instruction.is_empty()))
        .then_some(previous.id);
        let review = self.assignment(Kind::Maintain);
        let unfinished = review.run_id.filter(|_| review.status != Status::Completed);
        state::reopen(&mut self.stages, kind, instruction).map_err(Error::conflict)?;
        let ids = self.dispatch(db, profile, Some(kind)).await?;
        // A retry keeps queued reports and requeues an unfinished review without
        // its approval. An explicit change to completed work starts a new queue.
        if let Some(previous) = writer_retry {
            sqlx::query(
                "INSERT INTO planning.event (stage_id, kind, detail)
                 SELECT $2, e.kind, e.detail FROM planning.event e
                 JOIN execution.report p ON p.id=(e.detail->>'report_id')::uuid
                 JOIN execution.run r ON r.id=p.run_id AND r.generation=p.generation
                 WHERE e.stage_id=$1 AND e.kind='report_ready' AND r.project_id=$3
                   AND (p.run_id=$4 OR NOT EXISTS (
                       SELECT FROM planning.event seen WHERE seen.stage_id=$1
                         AND seen.kind='report_assigned' AND seen.detail=e.detail))",
            )
            .bind(previous)
            .bind(self.assignment(kind).id)
            .bind(self.project_id)
            .bind(unfinished)
            .execute(db)
            .await?;
        }
        Ok(ids)
    }

    /// Reports can arrive while a person reviews another run or while a worker
    /// is busy. Consume each current report once, in order, for this implementation.
    async fn attach_report(&mut self, db: &mut PgConnection) -> Result<()> {
        let implementation = self.assignment(Kind::Implement);
        let review = self.assignment(Kind::Maintain);
        if implementation.status != Status::Completed
            || !(review.status == Status::Completed
                || (review.status == Status::Pending && review.run_id.is_none()))
        {
            return Ok(());
        }
        let key = implementation.id;
        let next = sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT p.id, p.run_id FROM planning.event e
             JOIN execution.report p ON p.id=(e.detail->>'report_id')::uuid
             JOIN execution.run r ON r.id=p.run_id AND r.generation=p.generation
             WHERE e.stage_id=$1 AND e.kind='report_ready' AND r.project_id=$2
               AND NOT EXISTS (SELECT FROM planning.event seen WHERE seen.stage_id=$1
                   AND seen.kind='report_assigned' AND seen.detail=e.detail)
             ORDER BY p.created_at, p.id LIMIT 1",
        )
        .bind(key)
        .bind(self.project_id)
        .fetch_optional(&mut *db)
        .await?;
        if let Some((report, run)) = next {
            if review.status == Status::Completed {
                self.save(db, Some(review.id)).await?;
                self.stages[Kind::Maintain as usize].replace();
            }
            self.stages[Kind::Maintain as usize].run_id = Some(run);
            store::event(db, key, "report_assigned", json!({"report_id":report})).await?;
        }
        Ok(())
    }
}

async fn create(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Json(request): Json<Begin>,
) -> Result<Json<Workflow>> {
    check_instruction(&request.instruction)?;
    let product = app.project(project).await?;
    let profile = app.profile().await?;
    let mut tx = store::lock(&app, project).await?;
    if let Some(key) = request.request_id
        && let Some(id) = sqlx::query_scalar(
            "SELECT id FROM planning.workflow WHERE account_id=$1 AND project_id=$2 AND request_id=$3",
        ).bind(app.account_id).bind(project).bind(key).fetch_optional(&mut *tx).await?
    {
        let existing = store::load(&mut tx,app.account_id,project,id).await?;
        if existing.instruction != request.instruction {
            return Err(Error::conflict("This request ID already identifies a different assessment."));
        }
        tx.commit().await?;
        return Ok(Json(existing));
    }
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM planning.workflow WHERE project_id=$1 AND status='running')",
    )
    .bind(project)
    .fetch_one(&mut *tx)
    .await?;
    if active {
        return Err(Error::conflict("This project has an active workflow."));
    }
    let previous = store::latest(&mut tx, app.account_id, project).await?;
    let mut flow = Workflow::new(&app, &product, request.instruction)?;
    flow.authorize(&mut tx, &product.repo, false).await?;
    flow.insert(&mut tx, app.account_id, request.request_id)
        .await?;
    let ids = flow.dispatch(&mut tx, &profile, None).await?;
    tx.commit().await?;
    if let Some(previous) = previous {
        for stage in Kind::ALL {
            checkpoints::clear(&app, previous, stage);
        }
    }
    worker::launch(app, &flow, ids);
    Ok(Json(flow))
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Approve,
    Stop,
    Retry,
    Steer,
    Changes,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Command {
    action: Action,
    stage: Kind,
    assignment_id: Option<Uuid>,
    base: Option<String>,
    #[serde(default)]
    active_turns: Vec<String>,
    #[serde(default)]
    instruction: String,
}

impl Command {
    /// A second pass uses the same product evidence and the same directions.
    /// A change request in design or implementation can rewrite existing work.
    fn revisit_gaps(&self, item: &state::Assignment) -> bool {
        self.action == Action::Retry
            && item.status == Status::Completed
            && !item.gaps.is_empty()
            && self.assignment_id == Some(item.id)
            && self.base.is_some()
            && self.instruction.is_empty()
            && match item.stage {
                Kind::Scope => true,
                Kind::Describe | Kind::Implement => item.instruction.trim().is_empty(),
                _ => false,
            }
    }

    fn validate(&self, flow: &Workflow) -> Result<()> {
        use Action::*;
        check_instruction(&self.instruction)?;
        let item = flow.assignment(self.stage);
        if self.assignment_id.is_some_and(|id| item.id != id)
            || (item.pending_write.is_some() && self.action != Retry)
        {
            return Err(Error::conflict(
                "The assignment changed. Refresh the workflow.",
            ));
        }
        if !matches!(
            (self.action, item.status),
            (Approve, Status::Waiting)
                | (Stop | Steer, Status::Running)
                | (Retry, Status::Failed | Status::Stopped)
                | (Changes, Status::Completed)
        ) && !self.revisit_gaps(item)
        {
            return Err(Error::conflict(
                "The stage cannot accept this control in its current state.",
            ));
        }
        if matches!(self.action, Changes | Steer) && self.instruction.trim().is_empty() {
            return Err(Error::bad("Describe the requested change."));
        }
        if item.status == Status::Completed
            && state::free_turns(&flow.stages, flow.budget.max_agent_turns as i32, flow.turns) == 0
        {
            return Err(Error::conflict(
                "No agent turns are available to revise completed work. Wait for active stages or start a new assessment.",
            ));
        }
        Ok(())
    }
}

async fn control(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Json(command): Json<Command>,
) -> Result<Json<Workflow>> {
    // Stop remains available when a checkout has moved or disappeared.
    let product = app.project(project).await;
    let profile = app.profile().await?;
    let mut tx = store::lock(&app, project).await?;
    if store::latest(&mut tx, app.account_id, project).await? != Some(id) {
        return Err(Error::conflict("Older workflows are read-only."));
    }
    let mut flow = store::load(&mut tx, app.account_id, project, id).await?;
    command.validate(&flow)?;
    let kind = command.stage;
    let key = flow.assignment(kind).id;
    let mut claimed = vec![];
    let mut interrupt = None;
    match command.action {
        Action::Steer => {
            flow.authorize(&mut tx, &product?.repo, kind == Kind::Maintain)
                .await?;
            let stage = app
                .workflows
                .active(key)
                .await
                .ok_or_else(|| Error::conflict("The worker is not in an active turn."))?;
            stage
                .steer_active(&command.active_turns, &command.instruction)
                .map_err(|e| Error::conflict(e.to_string()))?;
        }
        Action::Stop => {
            interrupt = app.workflows.active(key).await;
            flow.stop(
                kind,
                interrupt.as_ref(),
                "Stopped by the user. Earlier commits are unchanged.",
            );
            claimed = flow.dispatch(&mut tx, &profile, None).await?;
        }
        Action::Approve | Action::Retry | Action::Changes => {
            let product = product?;
            flow.authorize(&mut tx, &product.repo, kind == Kind::Maintain)
                .await?;
            flow.head = product.repo.head()?;
            if command.base.as_ref().is_some_and(|base| base != &flow.head) {
                return Err(Error::conflict(
                    "The test repository changed. Review the new revision first.",
                ));
            }
            let assignment = &mut flow.stages[kind as usize];
            if let Some(saved) = proposal::recover(&product.repo, assignment)? {
                assignment.revision = saved;
                assignment.finish(Status::Completed, "Verified the completed Git handoff.");
                claimed = flow.dispatch(&mut tx, &profile, None).await?;
            } else if command.action == Action::Approve {
                assignment.instruction = command.instruction.clone();
                claimed = flow.dispatch(&mut tx, &profile, Some(kind)).await?;
            } else {
                claimed = flow
                    .reopen(&mut tx, &profile, kind, &command.instruction)
                    .await?;
            }
        }
    }
    let clear = command.action == Action::Changes
        || (command.action == Action::Retry && flow.assignment(kind).status == Status::Completed);
    store::event(&mut tx, key, "control", command).await?;
    tx.commit().await?;
    if clear {
        checkpoints::clear(&app, id, kind);
    }
    if let Some(stage) = interrupt {
        stage.stop();
    }
    worker::launch(app, &flow, claimed);
    Ok(Json(flow))
}

/// A run report supplies evidence to the maintenance gate. The flow never starts a run.
pub(crate) async fn on_report(app: &App, project: Uuid, run: Uuid) -> Result<()> {
    let product = app.project(project).await?;
    let profile = app.profile().await?;
    let mut tx = store::lock(app, project).await?;
    let Some(id) = store::latest(&mut tx, app.account_id, project).await? else {
        return Ok(());
    };
    let mut flow = store::load(&mut tx, app.account_id, project, id).await?;
    flow.validate_settings(&mut tx).await?;
    let key = flow.assignment(Kind::Implement).id;
    let report: Uuid = sqlx::query_scalar(
        "SELECT p.id FROM execution.run r JOIN execution.report p ON p.run_id=r.id AND p.generation=r.generation
         WHERE r.id=$1 AND r.project_id=$2 AND r.account_id=$3",
    )
    .bind(run)
    .bind(project)
    .bind(app.account_id)
    .fetch_one(&mut *tx).await?;
    let requested=sqlx::query(
        "INSERT INTO planning.event (stage_id,kind,detail) SELECT $1,'report_ready',$2
         WHERE NOT EXISTS (SELECT FROM planning.event WHERE stage_id=$1 AND kind='report_ready' AND detail=$2)",
    ).bind(key).bind(json!({"report_id":report})).execute(&mut *tx).await?;
    if requested.rows_affected() == 0 {
        return Ok(());
    }
    // A draft can run while the writer is still waiting or working. Queue its
    // report now and let implementation completion dispatch maintenance.
    if flow.assignment(Kind::Implement).status != Status::Completed {
        tx.commit().await?;
        return Ok(());
    }
    let mut interrupt = None;
    let review = flow.assignment(Kind::Maintain);
    // A retry or a manual observation changed the exact report under review.
    // Invalidate that approval target, without interrupting a different run.
    if review.run_id == Some(run) && review.status != Status::Completed {
        if review.status == Status::Running {
            let prior = review.id;
            interrupt = app.workflows.active(prior).await;
            flow.stop(
                Kind::Maintain,
                interrupt.as_ref(),
                "A newer report replaced this review.",
            );
            flow.save(&mut tx, Some(prior)).await?;
        }
        flow.stages[Kind::Maintain as usize].replace();
    }
    flow.head = product.repo.head()?;
    let ids = flow.dispatch(&mut tx, &profile, None).await?;
    tx.commit().await?;
    if let Some(stage) = interrupt {
        stage.stop();
    }
    worker::launch(app.clone(), &flow, ids);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_repo::Change;

    #[test]
    fn plan_reads_only_the_selected_snapshot() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let app = temp.path().join("app");
        std::fs::create_dir(&app)?;
        let repo = Repo::open(&app, None, &temp.path().join("tests"))?;
        let initial = repo.init()?;
        let prior = repo.commit(
            &initial,
            "Tester",
            "Record scope",
            &[Change::write(
                SOFTWARE,
                serde_json::to_vec(&airstrike_discovery::Inventory::default())?,
            )],
        )?;
        repo.commit(
            &prior,
            "Tester",
            "Change scope",
            &[Change::write(PLAN, r#"{"version":2}"#)],
        )?;
        assert!(snapshot(&repo, None).is_err());
        assert_eq!(snapshot(&repo, Some(prior))?.inventory.unwrap().version, 1);
        assert!(snapshot(&repo, Some(initial))?.inventory.is_none());
        assert!(snapshot(&repo, Some("main".into())).is_err());
        Ok(())
    }

    #[test]
    fn second_pass_requires_a_gap_and_the_reviewed_assignment_without_new_guidance() {
        for stage in Kind::ALL {
            let mut item = state::Assignment::new(stage);
            item.status = Status::Completed;
            let mut retry: Command = serde_json::from_value(json!({
                "action": "retry", "stage": stage, "assignment_id": item.id, "base": "current"
            }))
            .unwrap();
            assert!(!retry.revisit_gaps(&item));
            item.gaps.push("No proposal for the boundary check.".into());
            assert_eq!(
                retry.revisit_gaps(&item),
                matches!(stage, Kind::Scope | Kind::Describe | Kind::Implement)
            );
            item.instruction = "Rewrite the affected families.".into();
            assert_eq!(retry.revisit_gaps(&item), stage == Kind::Scope);
            item.instruction.clear();
            retry.instruction = "Change the scope.".into();
            assert!(!retry.revisit_gaps(&item));
            retry.instruction.clear();
            retry.base = None;
            assert!(!retry.revisit_gaps(&item));
            retry.base = Some("current".into());
            retry.assignment_id = Some(Uuid::now_v7());
            assert!(!retry.revisit_gaps(&item));
        }
    }

    #[test]
    fn workflow_input_never_grants_execution_authority() {
        let command = json!({"action":"run","stage":"implement"});
        assert!(serde_json::from_value::<Command>(command).is_err());
        assert!(serde_json::from_value::<Begin>(json!({"execute":true})).is_err());
        assert!(check_instruction("Authorization: Bearer fake-private-credential").is_err());
    }
}
