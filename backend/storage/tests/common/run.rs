use airstrike_model::{Assignment, Attempt, Job, Plan, Run, State, Target, Trial, digest};
use airstrike_storage::{Actor, Command, Store};
use chrono::Utc;
use uuid::Uuid;

/// A real persisted run with one active attempt for log, evidence and control tests.
#[allow(dead_code)]
pub async fn run(store: &Store, actor: &Actor, target: &Target) -> anyhow::Result<Run> {
    let run = draft(store, actor, target).await?;
    let cmd = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    Ok(store
        .scope(actor.id, target.id)
        .create_run(&cmd, target.revision, &run)
        .await?)
}

pub async fn draft(store: &Store, actor: &Actor, target: &Target) -> anyhow::Result<Run> {
    let scope = store.scope(actor.id, target.id);
    let mut plan = Plan {
        target_id: target.id,
        revision: target.revision,
        source: target.source.clone(),
        source_revision: target.source_revision.clone(),
        definition: scope.definition(target.revision).await?,
        compiler: "fixture".into(),
        assignments: vec![Assignment {
            key: "first".into(),
            case: "basic".into(),
            trials: 1,
            min_pass: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    plan.digest = digest(&plan);
    let now = Utc::now();
    Ok(Run {
        id: Uuid::now_v7(),
        target_id: target.id,
        revision: 1,
        actor: actor.name.clone(),
        plan,
        created_at: now,
        started_at: Some(now),
        status: State::Running,
        jobs: vec![Job {
            id: Uuid::now_v7(),
            assignment_key: "first".into(),
            status: State::Running,
            started_at: Some(now),
            trials: vec![Trial {
                id: Uuid::now_v7(),
                ordinal: 1,
                attempts: vec![Attempt {
                    id: Uuid::now_v7(),
                    ordinal: 1,
                    status: State::Running,
                    started_at: now,
                    ..Default::default()
                }],
            }],
            ..Default::default()
        }],
        ..Default::default()
    })
}
