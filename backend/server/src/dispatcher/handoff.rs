//! Handoff files are fixed, opaque outputs of the two preparation phases.
//! The operator's enrolled command decides which files are permitted.

use airstrike_model::{Step, Task};
use airstrike_workers::{MAX_INPUT_BYTES, Outcome, OutcomeState, WorkerProfile};

const BUILD: &str = "build.bin";
const FIXTURE: &str = "fixture.bin";
const BINARY: &str = "application/octet-stream";

fn publication(step: &str) -> Option<&'static str> {
    match step {
        "_build" => Some(BUILD),
        "_fixture" => Some(FIXTURE),
        _ => None,
    }
}

/// A remote worker and the server can have different configurations. Check
/// every reply, including a journal replay, before publishing any attachment.
pub(super) fn validate(
    profile: &WorkerProfile,
    step: &Step,
    outcome: &Outcome,
) -> Result<(), &'static str> {
    let files = &outcome.files;
    let Task::Command { command } = &step.task else {
        return if files
            .iter()
            .any(|f| matches!(f.name.as_str(), BUILD | FIXTURE))
        {
            Err("Unexpected preparation output outside an enrolled command")
        } else {
            Ok(())
        };
    };
    let publish = profile
        .commands
        .get(command)
        .is_some_and(|spec| spec.publish);
    if !publish || outcome.state != OutcomeState::Completed || outcome.exit_code != Some(0) {
        return if files.is_empty() {
            Ok(())
        } else {
            Err("Worker returned an unauthorized command attachment")
        };
    }
    let expected = publication(&step.key).ok_or("Only preparation commands can publish")?;
    match files.as_slice() {
        [file]
            if file.name == expected
                && file.media_type == BINARY
                && (1..=MAX_INPUT_BYTES).contains(&file.data.len())
                && outcome.http_status.is_none() =>
        {
            Ok(())
        }
        _ => Err("Missing or invalid preparation output"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_workers::{CommandSpec, WorkerFile};

    #[test]
    fn publication_requires_one_matching_file_from_a_successful_enrolled_phase() {
        let mut profile = WorkerProfile::default();
        let mut step = Step {
            key: "_build".into(),
            task: Task::Command {
                command: "compile".into(),
            },
            ..Default::default()
        };
        let mut receipt = Outcome::completed();
        receipt.exit_code = Some(0);
        let file = WorkerFile {
            name: BUILD.into(),
            media_type: BINARY.into(),
            data: vec![0, 255],
        };
        receipt.files.push(file);
        assert!(validate(&profile, &step, &receipt).is_err());
        profile.commands.insert(
            "compile".into(),
            CommandSpec {
                publish: true,
                ..Default::default()
            },
        );
        assert!(validate(&profile, &step, &receipt).is_ok());
        let changes: [fn(&mut Outcome); 7] = [
            |o| o.files.clear(),
            |o| o.files.push(o.files[0].clone()),
            |o| o.files[0].name = FIXTURE.into(),
            |o| o.files[0].media_type = "text/plain".into(),
            |o| o.files[0].data.clear(),
            |o| o.exit_code = Some(1),
            |o| o.state = OutcomeState::Uncertain,
        ];
        for tamper in changes {
            let mut changed = receipt.clone();
            tamper(&mut changed);
            assert!(validate(&profile, &step, &changed).is_err());
        }
        step.key = "test".into();
        assert!(validate(&profile, &step, &receipt).is_err());
        step.task = Task::default();
        assert!(validate(&profile, &step, &receipt).is_err());
    }
}
