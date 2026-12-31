//! Only user commands can change the state or interpretation of an existing
//! run. A correction and a retry both preserve the earlier report generation.

use super::{
    queries::{self, Run},
    reports,
    worker::Job,
};
use crate::{App, Error, Result};
use airstrike_executor::{
    Control, Event, ManualObservation, PARSER_REVISION, RunResult, Start, Workspace, observe_batch,
    read_checkpoint, reinterpret,
};
use anyhow::{Context, ensure};
use axum::{
    Json,
    extract::{Path, State},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Pause,
    Resume,
    Stop,
    Retry,
    Recover,
    Reparse,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Command {
    action: Action,
    generation: i32,
}

#[derive(Deserialize)]
pub(super) struct Observation {
    generation: i32,
    #[serde(flatten)]
    entries: Entries,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Entries {
    Single(Entry),
    Batch { observations: Vec<Entry> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    case_id: String,
    revision: u32,
    variant_id: String,
    target: String,
    attempt: u32,
    check_id: String,
    action: String,
    actual: Value,
    evidence: String,
    judgment: Option<bool>,
}

impl Observation {
    fn signed(self, observer: &str) -> Result<Vec<ManualObservation>> {
        let entries = match self.entries {
            Entries::Single(entry) => vec![entry],
            Entries::Batch { observations } => observations,
        };
        if entries.is_empty() {
            return Err(Error::bad("Supply at least one observation."));
        }
        entries
            .into_iter()
            .map(|entry| entry.signed(observer))
            .collect()
    }
}

impl Entry {
    fn signed(self, observer: &str) -> Result<ManualObservation> {
        if reports::contains_nul(&self.actual) {
            return Err(Error::bad("Remove NUL bytes from the observation."));
        }
        for text in [&self.action, &self.evidence, &self.actual.to_string()] {
            if text.contains('\0') || airstrike_discovery::redact(text) != *text {
                return Err(Error::bad(
                    "Remove credentials and control bytes from the observation.",
                ));
            }
        }
        Ok(ManualObservation {
            case_id: self.case_id,
            revision: self.revision,
            variant_id: self.variant_id,
            target: self.target,
            attempt: self.attempt,
            check_id: self.check_id,
            observer: observer.into(),
            time: Utc::now(),
            action: self.action,
            actual: self.actual,
            evidence: self.evidence,
            judgment: self.judgment,
        })
    }
}

fn finished(run: &Run) -> bool {
    matches!(run.status.as_str(), "completed" | "stopped")
        || run.status == "interrupted"
            && run.error.is_empty()
            && run
                .result
                .as_ref()
                .is_some_and(|record| record.state == "interrupted")
}

// A revised interpretation may identify different native attempts. Never
// apply an observation by position or retry using the older verdicts.
fn ensure_current(
    saved: &RunResult,
    checkpoint: &RunResult,
    targets: &[reports::Assignment],
) -> Result<()> {
    if !reports::same_attempts(saved, checkpoint, targets) {
        return Err(Error::conflict(
            "The saved interpretation differs from the original attempts. Start a new run.",
        ));
    }
    Ok(())
}

pub(super) async fn control(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Json(input): Json<Command>,
) -> Result<Json<Run>> {
    let job = Job {
        project,
        id,
        generation: input.generation,
    };
    match input.action {
        Action::Pause => job.steer(&app, Control::Pause).await?,
        Action::Resume => job.steer(&app, Control::Run).await?,
        Action::Stop => job.steer(&app, Control::Stop).await?,
        Action::Reparse => correct(app.clone(), job, None).await?,
        action => {
            let run = queries::lookup(&app, project, id).await?;
            let start = match action {
                Action::Retry if finished(&run) => {
                    let (product, frozen, selection) = job.inputs(&app).await?;
                    frozen.authorize(&app, &product, &selection)?;
                    let saved = run
                        .result
                        .ok_or_else(|| Error::conflict("No saved report."))?;
                    tokio::task::spawn_blocking(move || -> Result<()> {
                        let workspace = Workspace::new(
                            Default::default(),
                            None,
                            product.repo.output_dir(&id.to_string())?,
                        );
                        let (original, eligible) = frozen.campaign.read_retry_checkpoint(&workspace)?;
                        ensure_current(&saved, &original, &[])?;
                        if !eligible {
                            return Err(Error::conflict(
                                "No work is eligible for retry. Check the latest attempts, pending observations, cleanup and remaining budget.",
                            ));
                        }
                        Ok(())
                    })
                    .await??;
                    Start::Retry
                }
                Action::Recover
                    if !finished(&run)
                        && matches!(run.status.as_str(), "interrupted" | "failed") =>
                {
                    Start::Recover
                }
                _ => return Err(Error::conflict("This run cannot accept that command.")),
            };
            job.claim(&app, &run.status).await?;
            job.launch(
                app.clone(),
                start,
                (run.generation > 0).then_some(run.parser_revision),
            );
        }
    }
    Ok(Json(queries::lookup(&app, project, id).await?))
}

pub(super) async fn observation(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Json(input): Json<Observation>,
) -> Result<Json<Run>> {
    let job = Job {
        project,
        id,
        generation: input.generation,
    };
    correct(app.clone(), job, Some(input.signed(&app.user)?)).await?;
    Ok(Json(queries::lookup(&app, project, id).await?))
}

/// Do not abandon an accepted correction when the browser disconnects. The
/// manual path changes the checkpoint. The parser path reads evidence only.
async fn correct(app: App, job: Job, manual: Option<Vec<ManualObservation>>) -> Result<()> {
    tokio::spawn(async move {
        let current = queries::lookup(&app, job.project, job.id).await?;
        if !finished(&current) {
            return Err(Error::conflict("Wait for the campaign to finish."));
        }
        if manual.is_none() && current.reparse_revision.is_none() {
            return Err(Error::conflict(
                "This run has no native evidence to reparse.",
            ));
        }
        let (project, frozen, _) = job.inputs(&app).await?;
        // Adding an observation never reinterprets the worker receipts.
        let (known, parser_revision) = if manual.is_none() {
            (
                reports::digests(&app, job.project, job.id).await?,
                PARSER_REVISION.into(),
            )
        } else {
            (Default::default(), current.parser_revision)
        };
        let saved = current
            .result
            .ok_or_else(|| Error::conflict("No saved report."))?;
        let review = frozen.clone();
        let repo = project.repo.clone();
        job.claim(&app, &current.status).await?;
        let update = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            let id = job.id.to_string();
            let workspace = Workspace::new(Default::default(), None, repo.output_dir(&id)?);
            let campaign = &review.campaign;
            if let Some(manual) = manual {
                // Only later generations can contain a reinterpretation.
                let targets: Vec<_> = manual
                    .iter()
                    .filter(|_| job.generation > 1)
                    .map(|m| (m.case_id.clone(), m.variant_id.clone(), m.target.clone()))
                    .collect();
                let result = observe_batch(campaign, &workspace, manual, |current| {
                    Ok(ensure_current(&saved, current, &targets)?)
                })?;
                return Ok((result, (job.generation > 1).then_some(saved.0)));
            }
            let mut previous = saved.0;
            if let Ok(checkpoint) = read_checkpoint(campaign, &workspace) {
                previous.events = checkpoint.events;
            }
            let mut result = reinterpret(campaign, &previous, |path| {
                ensure!(reports::worker_path(path), "Unrecognized evidence file.");
                let expected = known
                    .get(path)
                    .context("Missing original evidence digest.")?;
                let bytes = repo.read_output(&id, path)?;
                ensure!(
                    reports::digest(&bytes) == *expected,
                    "Evidence changed after the original run."
                );
                Ok(bytes)
            })?;
            result.events.push(Event {
                source: "parser".into(),
                sequence: job.generation as u64 + 1,
                time: Utc::now(),
                event: format!("Reparsed saved evidence with {PARSER_REVISION}"),
                case_id: String::new(),
                variant_id: String::new(),
                step_id: String::new(),
                attempt: 0,
                evidence: String::new(),
            });
            Ok((result, None))
        })
        .await;
        let (result, observed) = match update {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => {
                job.release(&app, &current.status, &current.error).await;
                return Err(error.into());
            }
            Err(error) => {
                job.release(
                    &app,
                    "failed",
                    "The worker stopped during the correction. Recover the checkpoint.",
                )
                .await;
                return Err(error.into());
            }
        };
        if let Err(error) = reports::save(
            &app,
            &project,
            job,
            frozen,
            result,
            parser_revision,
            observed,
        )
        .await
        {
            job.release(&app, "failed", &error.to_string()).await;
            return Err(error);
        }
        Ok(())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn server_supplies_the_observer_and_time_and_rejects_credentials() {
        let mut input = json!({
            "generation":1,"case_id":"read","revision":1,"variant_id":"one","target":"local",
            "attempt":1,"check_id":"text","action":"Read the saved value","actual":null,
            "evidence":"Saw an empty field","judgment":true
        });
        let signed = serde_json::from_value::<Observation>(input.clone())
            .unwrap()
            .signed("Ada")
            .unwrap();
        assert_eq!(signed.len(), 1);
        assert_eq!(signed[0].observer, "Ada");
        assert_eq!(signed[0].actual, Value::Null);
        input["observer"] = json!("Another person");
        assert!(serde_json::from_value::<Observation>(input.clone()).is_err());
        input.as_object_mut().unwrap().remove("observer");
        for invalid in [
            json!({"password":"private"}),
            json!({"key":[{"value":"a\0b"}]}),
            json!({"a\0b": "value"}),
        ] {
            input["actual"] = invalid;
            assert!(
                serde_json::from_value::<Observation>(input.clone())
                    .unwrap()
                    .signed("Ada")
                    .is_err()
            );
        }
        input["actual"] = json!(r"literal \u0000");
        assert!(
            serde_json::from_value::<Observation>(input)
                .unwrap()
                .signed("Ada")
                .is_ok()
        );
    }

    #[test]
    fn require_one_generation_and_validate_every_entry_in_a_batch() {
        let entry = json!({
            "case_id":"read","revision":1,"variant_id":"one","target":"local",
            "attempt":1,"check_id":"text","action":"Read the saved value","actual":null,
            "evidence":"Saw an empty field","judgment":null
        });
        let mut input = json!({"generation":1,"observations":[entry,entry]});
        input["observations"][1]["target"] = json!("device");
        let decode = |value| serde_json::from_value::<Observation>(value);
        let signed = decode(input.clone()).unwrap().signed("Ada").unwrap();
        assert_eq!(signed.len(), 2);
        assert!(signed.iter().all(|item| item.observer == "Ada"));
        assert!(
            decode(json!({"generation":1,"observations":[]}))
                .unwrap()
                .signed("Ada")
                .is_err()
        );
        for key in ["generation", "observer", "time"] {
            let mut extra = input.clone();
            extra["observations"][1][key] = json!(1);
            assert!(decode(extra).is_err());
        }
        input["observations"][1]["actual"] = json!({"password":"private"});
        assert!(decode(input.clone()).unwrap().signed("Ada").is_err());
        input["case_id"] = json!("read");
        assert!(decode(input).is_err());
    }

    #[test]
    fn only_unrelated_observations_can_pass_a_changed_native_attempt() {
        let saved: RunResult = serde_json::from_value(json!({
            "run_id":"one","test_revision":"tests","source_revision":"src","state":"completed",
            "results":[{"case_id":"read","revision":1,"variant_id":"guest","target":"local",
                "build":"revision","profile_id":"direct","native_id":"read","outcome":"failed",
                "reason":"reply","attempts":[{"attempt":1,"native_attempt":1,"started":true,
                    "outcome":"failed","reason":"reply","checks":[],"trials":0,
                    "evidence":["invocation-2/process.json","invocation-2/junit.xml"]}]}],
            "issues":[],"unknown":[],"events":[],
            "discovered":1,"collected":1,"elapsed_ms":10,"runner_ms":0
        }))
        .unwrap();
        let mut checkpoint = saved.clone();
        assert!(ensure_current(&saved, &checkpoint, &[]).is_ok());
        checkpoint.results[0].outcome = airstrike_executor::Outcome::Passed;
        assert!(ensure_current(&saved, &checkpoint, &[]).is_err());
        let same = [("read".into(), "guest".into(), "local".into())];
        let other = [("read".into(), "guest".into(), "device".into())];
        assert!(ensure_current(&saved, &checkpoint, &same).is_err());
        assert!(ensure_current(&saved, &checkpoint, &other).is_ok());
        checkpoint.results[0].attempts[0].evidence.pop();
        assert!(ensure_current(&saved, &checkpoint, &other).is_err());
    }
}
