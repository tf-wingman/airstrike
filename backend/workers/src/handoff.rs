//! Fixed phase artifacts are opaque data, never paths supplied by a case.
//! The server verifies attempt and artifact provenance. Every worker checks
//! the phase ordering, local command grant and byte limits independently.

use airstrike_model::Task;
use anyhow::{Result, ensure};

use crate::{CommandSpec, Invocation, MAX_INPUT_BYTES, WorkerFile, evidence::Evidence};

const BUILD: &str = "build.bin";
const FIXTURE: &str = "fixture.bin";
const TYPE: &str = "application/octet-stream";

pub(crate) fn validate(spec: &CommandSpec) -> Result<()> {
    ensure!(
        spec.inputs.len() <= 2
            && spec
                .inputs
                .iter()
                .all(|name| { name == BUILD || (name == FIXTURE && !spec.publish) })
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
    if spec.publish {
        return Err("Publication is unavailable on this worker");
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) async fn stage(work: &std::path::Path, files: &[WorkerFile]) -> Result<()> {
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
pub(crate) async fn stage(_: &std::path::Path, files: &[WorkerFile]) -> Result<()> {
    ensure!(files.is_empty(), "Staging requires a Unix worker");
    Ok(())
}
