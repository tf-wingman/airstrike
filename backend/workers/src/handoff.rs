//! Fixed phase artifacts are opaque data, never paths supplied by a case.
//! The server verifies attempt and artifact provenance. Every worker checks
//! the phase ordering, local command grant and byte limits independently.

use std::path::Path;

use airstrike_model::Task;
use anyhow::{Result, ensure};
use tokio::{fs::File, io::AsyncReadExt};

use crate::{
    CommandSpec, Invocation, MAX_INPUT_BYTES, Outcome, OutcomeState, WorkerFile, WorkerProfile,
    evidence::Evidence,
};

const BUILD: &str = "build.bin";
const FIXTURE: &str = "fixture.bin";
const TYPE: &str = "application/octet-stream";
const OUTPUT: &str = "output.bin";

fn publication(step: &str) -> Option<&'static str> {
    match step {
        "_build" => Some(BUILD),
        "_fixture" => Some(FIXTURE),
        _ => None,
    }
}

pub(crate) fn validate(spec: &CommandSpec) -> Result<()> {
    ensure!(
        spec.inputs.len() <= 2
            && spec
                .inputs
                .iter()
                .all(|name| name == BUILD || (name == FIXTURE && !spec.publish))
            && spec.inputs.windows(2).all(|pair| pair[0] != pair[1]),
        "Invalid or impossible command input grant"
    );
    Ok(())
}

fn valid_file(file: &WorkerFile) -> bool {
    file.media_type == TYPE && (1..=MAX_INPUT_BYTES).contains(&file.data.len())
}

/// Only the exact base64 payloads receive an allowance beyond the normal
/// request budget. Reject impossible inputs before serializing or journaling.
pub(crate) fn payload_bytes(req: &Invocation) -> Result<usize> {
    if req.inputs.is_empty() {
        return Ok(0);
    }
    ensure!(
        matches!(req.task, Task::Command { .. })
            && req.inputs.len() <= 2
            && req
                .inputs
                .windows(2)
                .all(|pair| pair[0].name != pair[1].name),
        "Invalid command input list"
    );
    let mut bytes = 0;
    for file in &req.inputs {
        let available = match req.step_id.as_str() {
            "_build" => false,
            "_fixture" => file.name == BUILD,
            _ => matches!(file.name.as_str(), BUILD | FIXTURE),
        };
        ensure!(available && valid_file(file), "Invalid command input file");
        bytes += file.data.len().div_ceil(3) * 4;
    }
    Ok(bytes)
}

pub(crate) fn authorize(
    req: &Invocation,
    spec: &CommandSpec,
    evidence: &Evidence,
) -> Result<(), &'static str> {
    if !req.inputs.iter().map(|file| &file.name).eq(&spec.inputs) {
        return Err("Command inputs do not match the Host grant");
    }
    if req
        .inputs
        .iter()
        .any(|file| !evidence.safe_file(&file.data))
    {
        return Err("Command input withheld by Host policy");
    }
    if spec.publish && publication(&req.step_id).is_none() {
        return Err("Only build and fixture commands may publish");
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) async fn stage(work: &Path, files: &[WorkerFile]) -> Result<()> {
    use tokio::{fs::OpenOptions, io::AsyncWriteExt};

    for input in files {
        // Derive the path from constants even after checking the grant.
        let path = match input.name.as_str() {
            BUILD => work.join(BUILD),
            FIXTURE => work.join(FIXTURE),
            _ => anyhow::bail!("Unknown command input"),
        };
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o400)
            .open(path)
            .await?;
        file.write_all(&input.data).await?;
        file.flush().await?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) async fn stage(_: &Path, files: &[WorkerFile]) -> Result<()> {
    ensure!(files.is_empty(), "Staging requires a Unix worker");
    Ok(())
}

/// Keep the original descriptor from before launch. Never open a path the
/// child might have replaced with a FIFO, device, hardlink or symlink.
pub(crate) struct Publisher {
    file: File,
    name: &'static str,
}

impl Publisher {
    pub(crate) async fn create(work: &Path, step: &str) -> Result<Self> {
        let name = publication(step).ok_or_else(|| anyhow::anyhow!("Invalid publisher"))?;
        let mut options = File::options();
        #[cfg(unix)]
        options.mode(0o600);
        let file = options
            .read(true)
            .write(true)
            .create_new(true)
            .open(work.join(OUTPUT))
            .await?;
        Ok(Self { file, name })
    }

    #[cfg(unix)]
    async fn check(&self, work: &Path) -> Result<std::fs::Metadata> {
        use std::os::unix::fs::MetadataExt;

        let slot = self.file.metadata().await?;
        let current = tokio::fs::symlink_metadata(work.join(OUTPUT)).await?;
        ensure!(
            current.is_file()
                && current.dev() == slot.dev()
                && current.ino() == slot.ino()
                && slot.nlink() == 1
                && (1..=MAX_INPUT_BYTES as u64).contains(&slot.len()),
            "Invalid output slot"
        );
        Ok(slot)
    }

    #[cfg(not(unix))]
    async fn check(&self, _: &Path) -> Result<std::fs::Metadata> {
        anyhow::bail!("Publication requires a Unix worker")
    }

    pub(crate) async fn collect(mut self, work: &Path) -> Result<WorkerFile> {
        let before = self.check(work).await?;
        let mut data = Vec::with_capacity(before.len() as usize);
        (&mut self.file)
            .take(MAX_INPUT_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .await?;
        let after = self.check(work).await?;
        ensure!(
            before.len() == data.len() as u64
                && after.len() == before.len()
                && after.modified()? == before.modified()?,
            "Output changed during collection"
        );
        Ok(WorkerFile {
            name: self.name.into(),
            media_type: TYPE.into(),
            data,
        })
    }
}

/// Verify both local publications and SSH replies before persisting bytes.
/// A remote Host may have a different grant or redaction list.
pub(crate) fn review(
    profile: &WorkerProfile,
    req: &Invocation,
    evidence: &Evidence,
    result: &mut Outcome,
) {
    let expected = matches!(&req.task, Task::Command { command }
        if profile.commands.get(command).is_some_and(|spec| spec.publish))
        && result.state == OutcomeState::Completed
        && result.exit_code == Some(0);
    let verified = match result.files.as_slice() {
        [] => !expected,
        [file]
            if matches!(
                req.task,
                Task::Browser {
                    screenshot: true,
                    ..
                }
            ) =>
        {
            file.name == "browser.png" && file.media_type == "image/png"
        }
        [file] => {
            expected
                && publication(&req.step_id) == Some(&file.name)
                && result.http_status.is_none()
                && valid_file(file)
                && evidence.safe_file(&file.data)
        }
        _ => false,
    };
    if !verified {
        result.files.clear();
        if result.state == OutcomeState::Completed {
            result.state = OutcomeState::Error;
            let gap = result.has_log_gap();
            result.message = "Unverified or sensitive worker output withheld".into();
            if gap {
                result.note_log_gap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn coordinator_rechecks_remote_files_before_saving_a_result() {
        let mut profile = WorkerProfile::default();
        profile.commands.insert(
            "make".into(),
            CommandSpec {
                publish: true,
                ..Default::default()
            },
        );
        let mut req = Invocation {
            target_id: Uuid::new_v4(),
            attempt_id: Uuid::new_v4(),
            step_id: "_build".into(),
            task: Task::Command {
                command: "make".into(),
            },
            timeout_ms: 1000,
            inputs: vec![],
        };
        let literals = ["coordinator-only".into()];
        let policy = Evidence::new(literals.iter(), None).unwrap();
        let mut ok = Outcome::completed();
        ok.exit_code = Some(0);
        ok.files.push(WorkerFile {
            name: BUILD.into(),
            media_type: TYPE.into(),
            data: vec![1],
        });
        let mut valid = ok.clone();
        review(&profile, &req, &policy, &mut valid);
        assert_eq!(valid, ok);
        let invalid: [fn(&mut Outcome); 6] = [
            |o| o.files.clear(),
            |o| o.files[0].name = FIXTURE.into(),
            |o| o.files[0].data = b"\xffcoordinator-only".to_vec(),
            |o| o.files[0].media_type = "text/plain".into(),
            |o| o.files.push(o.files[0].clone()),
            |o| o.exit_code = Some(1),
        ];
        for change in invalid {
            let mut reply = ok.clone();
            change(&mut reply);
            reply.note_log_gap();
            review(&profile, &req, &policy, &mut reply);
            assert!(reply.files.is_empty() && reply.has_log_gap());
            assert_eq!(reply.state, OutcomeState::Error);
        }
        let mut uncertain = Outcome::uncertain("Connection interrupted");
        uncertain.files.clone_from(&ok.files);
        review(&profile, &req, &policy, &mut uncertain);
        assert_eq!(uncertain, Outcome::uncertain("Connection interrupted"));
        req.task = Task::default();
        review(&profile, &req, &policy, &mut ok);
        assert_eq!(ok.state, OutcomeState::Error);
        assert!(ok.files.is_empty());
    }
}
