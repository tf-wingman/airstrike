use super::work::setup;
use airstrike_model::{Artifact, Attempt, ObservationState, Step, Task, TestCase};

const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// The dispatcher resolves only names requested by the enrolled command and
/// verifies the stored bytes. Here we check their provenance in this attempt.
pub(super) fn available(case: &TestCase, attempt: &Attempt, step: &Step) -> Vec<Artifact> {
    if !matches!(step.task, Task::Command { .. } | Task::CommandMap { .. }) {
        return Vec::new();
    }
    let history = &attempt.observations;
    let mut files = Vec::new();
    for ((phase, _, name), receipt) in setup(case).zip(history) {
        if phase == step.key {
            break;
        }
        let [file] = receipt.files.as_slice() else {
            continue;
        };
        if receipt.step != phase
            || receipt.state != ObservationState::Completed
            || receipt.exit_code != Some(0)
            || receipt.http_status.is_some()
            || file.name != name
            || file.media_type != "application/octet-stream"
            || file.id.is_nil()
            || !(1..=MAX_BYTES).contains(&file.bytes)
            || file.digest.len() != 64
            || !file
                .digest
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            continue;
        }
        // Neither a second receipt nor a same-named file on a different
        // operation can replace or disambiguate the original publication.
        if history.iter().filter(|o| o.step == phase).count() == 1
            && history
                .iter()
                .flat_map(|o| &o.files)
                .filter(|other| other.id == file.id || other.name == name)
                .count()
                == 1
        {
            files.push(file.clone());
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Observation;
    use uuid::Uuid;

    #[test]
    fn reject_malformed_ambiguous_or_unrelated_publications() {
        let mut case = TestCase {
            fixture: "prepare".into(),
            ..Default::default()
        };
        let command = Step {
            key: "verify".into(),
            task: Task::Command {
                command: "check".into(),
            },
            ..Default::default()
        };
        let file = Artifact {
            id: Uuid::now_v7(),
            name: "fixture.bin".into(),
            media_type: "application/octet-stream".into(),
            digest: "a".repeat(64),
            bytes: MAX_BYTES,
        };
        let receipt = Observation {
            step: "_fixture".into(),
            exit_code: Some(0),
            files: vec![file.clone()],
            ..Default::default()
        };
        let valid = Attempt {
            observations: vec![receipt.clone()],
            ..Default::default()
        };
        assert_eq!(available(&case, &valid, &command), [file]);
        assert!(available(&case, &valid, &Step::default()).is_empty());
        let corruptions: &[fn(&mut Observation)] = &[
            |o| o.step = "_build".into(),
            |o| o.state = ObservationState::Uncertain,
            |o| o.exit_code = Some(1),
            |o| o.http_status = Some(200),
            |o| o.files.clear(),
            |o| o.files.push(o.files[0].clone()),
            |o| o.files[0].id = Uuid::nil(),
            |o| o.files[0].name = "build.bin".into(),
            |o| o.files[0].media_type = "text/plain".into(),
            |o| o.files[0].bytes = 0,
            |o| o.files[0].bytes += 1,
            |o| o.files[0].digest = "z".repeat(64),
        ];
        for corrupt in corruptions {
            let mut attempt = valid.clone();
            corrupt(&mut attempt.observations[0]);
            assert!(available(&case, &attempt, &command).is_empty());
        }
        for conflict in ["step", "name", "id"] {
            let mut extra = receipt.clone();
            if conflict != "step" {
                extra.step = "other".into();
            }
            if conflict != "name" {
                extra.files[0].name = "other.bin".into();
            }
            if conflict != "id" {
                extra.files[0].id = Uuid::now_v7();
            }
            let mut attempt = valid.clone();
            attempt.observations.push(extra);
            assert!(available(&case, &attempt, &command).is_empty());
        }
        case.fixture.clear();
        assert!(available(&case, &valid, &command).is_empty());
    }
}
