use super::document::{Encoder, Field, table, text};
use super::outcomes::configuration;
use airstrike_model::{Attempt, Job, Observation, Run, Trial};
use std::borrow::Cow;
use std::collections::BTreeMap;

fn attempts(run: &Run) -> impl Iterator<Item = (&Job, &Trial, &Attempt)> {
    run.jobs.iter().flat_map(|job| {
        job.trials.iter().flat_map(move |trial| {
            trial
                .attempts
                .iter()
                .map(move |attempt| (job, trial, attempt))
        })
    })
}

fn observations(run: &Run) -> impl Iterator<Item = (&Attempt, &Observation)> {
    attempts(run).flat_map(|(_, _, a)| a.observations.iter().map(move |obs| (a, obs)))
}

pub(super) fn write(out: &mut impl Encoder, run: &Run) {
    let assignments: BTreeMap<_, _> = run.plan.assignments.iter().map(|a| (&a.key, a)).collect();
    table(
        out,
        "Jobs",
        [
            "Job",
            "Case",
            "Configuration",
            "Host",
            "Build host",
            "Status",
            "Trials",
            "Reason",
        ],
        run.jobs.iter().enumerate().map(|(i, j)| {
            let assignment = assignments.get(&j.assignment_key);
            let case = assignment.map(|a| &a.case).unwrap_or(&j.assignment_key);
            let config = assignment.map_or_else(|| text("Unknown"), |a| configuration(&a.config));
            let mut state = j.status.to_string();
            if j.held {
                state.push_str(" · held");
            }
            if j.quarantined {
                state.push_str(" · quarantined");
            }
            let trials = assignment.map_or_else(|| text(j.trials.len()), |a| text(a.trials));
            let mut reasons = Vec::new();
            if !j.reason.is_empty() {
                reasons.push(Cow::Borrowed(j.reason.as_str()));
            }
            if let Some(a) = assignment {
                if !a.blocked.is_empty() && a.blocked != j.reason {
                    reasons.push(Cow::Borrowed(a.blocked.as_str()));
                }
                reasons.extend(a.display_reasons());
            }
            [
                Field::Job {
                    number: i + 1,
                    id: j.id,
                },
                text(case),
                config,
                text(&j.host),
                text(&j.build_host),
                text(state),
                trials,
                text(reasons.join(" · ")),
            ]
        }),
    );
    table(
        out,
        "Attempts",
        ["Attempt", "Job", "Trial", "Number", "Status", "Reason"],
        attempts(run).map(|(job, trial, a)| {
            [
                Field::Attempt(a.id),
                text(job.id),
                text(format!("{} · {}", trial.ordinal, trial.id)),
                text(a.ordinal),
                text(a.status),
                text(&a.reason),
            ]
        }),
    );
    table(
        out,
        "Observations",
        [
            "Attempt", "Step", "State", "Receipt", "Duration", "Recorded", "Message",
        ],
        observations(run).map(|(a, obs)| {
            let mut receipt = Vec::new();
            if let Some(status) = obs.http_status {
                receipt.push(format!("HTTP {status}"));
            }
            if let Some(code) = obs.exit_code {
                receipt.push(format!("Exit {code}"));
            }
            [
                Field::AttemptRef(a.id),
                text(&obs.step),
                text(obs.state),
                text(receipt.join(" · ")),
                text(format!("{} ms", obs.duration_ms)),
                text(obs.observed_at),
                text(&obs.message),
            ]
        }),
    );
    table(
        out,
        "Grades",
        [
            "Attempt",
            "Step",
            "Expected behavior",
            "Judge",
            "Grade",
            "Reason",
            "Citations",
        ],
        observations(run).flat_map(|(a, obs)| {
            obs.grades.iter().map(move |grade| {
                let notice = if grade.provisional {
                    "Provisional. "
                } else {
                    ""
                };
                [
                    Field::AttemptRef(a.id),
                    text(&obs.step),
                    text(&grade.behavior),
                    text(format!(
                        "{} · {} {}",
                        grade.agent, grade.model, grade.effort
                    )),
                    Field::Decision(grade.verdict),
                    text(format!("{notice}{}", grade.reason)),
                    text(grade.citations.join(", ")),
                ]
            })
        }),
    );
    // Reference files by identity. Exports carry no bytes or bearer links.
    table(
        out,
        "Artifacts",
        [
            "Attempt", "Step", "Name", "Type", "Bytes", "SHA-256", "Artifact",
        ],
        observations(run).flat_map(|(a, obs)| {
            obs.files.iter().map(move |file| {
                [
                    Field::AttemptRef(a.id),
                    text(&obs.step),
                    text(&file.name),
                    text(&file.media_type),
                    text(file.bytes),
                    text(&file.digest),
                    text(file.id),
                ]
            })
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::render;
    use airstrike_model::State;
    use uuid::Uuid;

    #[test]
    fn report_selection_reasons_beside_current_blockers() {
        use airstrike_model::Assignment;
        let mut run = Run::default();
        run.plan.assignments.push(Assignment {
            trials: 3,
            reasons: vec!["Required by another case".into()],
            ..Default::default()
        });
        run.jobs.push(Job {
            reason: "No eligible host".into(),
            ..Default::default()
        });
        let text = render(&run, "text").unwrap();
        assert!(text.contains("3  |  No eligible host · Required by another case"));
    }

    #[test]
    fn evidence_rows_keep_grade_attribution_and_file_identity() {
        use airstrike_model::{Artifact, Grade, Verdict};
        let id = Uuid::now_v7();
        let obs = Observation {
            grades: vec![Grade {
                agent: "review".into(),
                verdict: Verdict::Inconclusive,
                provisional: true,
                citations: vec!["evidence-1".into()],
                ..Default::default()
            }],
            files: vec![Artifact {
                id,
                name: "proof.png".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let attempt = Attempt {
            observations: vec![obs],
            ..Default::default()
        };
        let trial = Trial {
            attempts: vec![attempt],
            ..Default::default()
        };
        let mut run = Run::default();
        run.jobs.push(Job {
            trials: vec![trial],
            ..Default::default()
        });
        let report = render(&run, "text").unwrap();
        for needle in [
            "review",
            "INCONCLUSIVE",
            "Provisional",
            "evidence-1",
            "proof.png",
            &id.to_string(),
        ] {
            assert!(report.contains(needle));
        }
    }

    #[test]
    fn retain_prior_attempts_and_quarantine_in_a_finished_run() {
        let mut run = Run {
            status: State::Finished,
            ..Default::default()
        };
        let first = Attempt {
            id: Uuid::now_v7(),
            ordinal: 1,
            status: State::Error,
            reason: "Transport failed".into(),
            ..Default::default()
        };
        let second = Attempt {
            id: Uuid::now_v7(),
            ordinal: 2,
            status: State::Finished,
            observations: vec![Observation {
                http_status: Some(204),
                stdout: "PRIVATE".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let trial = Trial {
            attempts: vec![first.clone(), second.clone()],
            ..Default::default()
        };
        run.jobs.push(Job {
            quarantined: true,
            trials: vec![trial],
            ..Default::default()
        });
        let report = render(&run, "text").unwrap();
        for needle in [
            "quarantined",
            "Transport failed",
            "HTTP 204",
            &first.id.to_string(),
            &second.id.to_string(),
        ] {
            assert!(report.contains(needle));
        }
        assert!(!report.contains("PRIVATE"));
    }
}
