//! Handoff files are fixed, opaque outputs of the two preparation phases.
//! The operator's enrolled command decides which files are permitted.

use super::request::Request;
use crate::artifacts::ArtifactStore;
use airstrike_model::{Artifact, Step, Task};
use airstrike_storage::Scope;
use airstrike_workers::{MAX_INPUT_BYTES, Outcome, OutcomeState, WorkerFile, WorkerProfile};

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

fn source<'a>(
    step: &str,
    name: &str,
    available: &'a [Artifact],
) -> Result<(&'static str, &'a Artifact), &'static str> {
    let phase = match (step, name) {
        ("_build", _) | ("_fixture", FIXTURE) => return Err("Invalid preparation order"),
        (_, BUILD) => "_build",
        (_, FIXTURE) => "_fixture",
        _ => return Err("Unrecognized preparation input"),
    };
    let mut matching = available.iter().filter(|file| file.name == name);
    let file = matching
        .next()
        .ok_or("Required preparation output is missing")?;
    if matching.next().is_some()
        || file.media_type != BINARY
        || !(1..=MAX_INPUT_BYTES as u64).contains(&file.bytes)
    {
        return Err("Ambiguous or invalid preparation output");
    }
    Ok((phase, file))
}

impl Request<'_> {
    /// Load only the files requested by this command and preserve their
    /// declared order. Journal lookup must reconstruct the identical payload.
    pub(super) async fn inputs(
        &self,
        scope: &Scope,
        artifacts: &ArtifactStore,
    ) -> Result<Vec<WorkerFile>, &'static str> {
        let Task::Command { command } = &self.step.task else {
            return Ok(Vec::new());
        };
        let spec = self
            .worker
            .profile()
            .commands
            .get(command)
            .ok_or("Command is no longer enrolled")?;
        if spec.publish && publication(&self.step.key).is_none() {
            return Err("Only preparation commands can publish");
        }
        let mut inputs = Vec::new();
        for name in &spec.inputs {
            let (phase, file) = source(&self.step.key, name, &self.work.attachments)?;
            let input = artifacts
                .get_step(scope, self.work, phase, file)
                .await
                .map_err(|_| "Preparation output could not be verified")?;
            inputs.push(input);
        }
        Ok(inputs)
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
    use airstrike_workers::CommandSpec;

    #[test]
    fn a_consumer_needs_one_distinct_earlier_source_per_requested_file() {
        let build = Artifact {
            name: BUILD.into(),
            media_type: BINARY.into(),
            bytes: 1,
            ..Default::default()
        };
        let fixture = Artifact {
            name: FIXTURE.into(),
            ..build.clone()
        };
        let sources = [build.clone(), fixture.clone()];
        assert_eq!(source("_fixture", BUILD, &sources), Ok(("_build", &build)));
        assert_eq!(
            source("test", FIXTURE, &sources),
            Ok(("_fixture", &fixture))
        );
        assert!(source("_build", BUILD, &sources).is_err());
        assert!(source("_fixture", FIXTURE, &sources).is_err());
        assert!(source("test", "../build.bin", &sources).is_err());
        assert!(source("test", BUILD, &[]).is_err());
        assert!(source("test", BUILD, &[build.clone(), build]).is_err());
    }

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
