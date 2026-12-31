//! One assignment per SSH process. The host proves protocol compatibility
//! before upload. Only a final START byte permits the runner to begin.

use crate::transfer;
use airstrike_sandbox::{Invocation, Outcome};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(crate) const HELLO: &[u8] = b"AirStrike worker v1\n";
pub(crate) const START: u8 = 1;
const MAX_HEADER: usize = 4 * 1024 * 1024;
pub(crate) const MAX_REPLY: usize = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) enum Reply {
    Finished(Outcome),
    Blocked,
}

// No host paths, mutable mounts or credential redaction lists cross the wire.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    source: bool,
    product: bool,
    program: String,
    args: Vec<String>,
    timeout: Duration,
    cwd: PathBuf,
    inputs: BTreeMap<String, String>,
    outputs: Vec<String>,
    max_bytes: usize,
    env: BTreeMap<String, String>,
}

pub(crate) async fn write_json(
    to: &mut (impl AsyncWrite + Unpin),
    value: &impl Serialize,
    limit: usize,
) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= limit, "remote message exceeds limit");
    to.write_u32(bytes.len() as u32).await?;
    to.write_all(&bytes).await?;
    to.flush().await?;
    Ok(())
}

pub(crate) async fn read_json<T: DeserializeOwned>(
    from: &mut (impl AsyncRead + Unpin),
    limit: usize,
) -> Result<T> {
    let size = from.read_u32().await? as usize;
    ensure!(size <= limit, "remote message exceeds limit");
    let mut bytes = vec![0; size];
    from.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub(crate) fn validate(invocation: &Invocation) -> Result<()> {
    ensure!(
        !invocation
            .inputs
            .keys()
            .chain(&invocation.outputs)
            .any(|name| airstrike_discovery::credential_path(name)),
        "credential paths cannot be remote input or output files"
    );
    ensure!(
        invocation.resources.is_empty(),
        "remote targets cannot share named resources"
    );
    ensure!(
        invocation.timeout <= Duration::from_secs(86_400)
            && invocation.outputs.len() <= 8
            && invocation.max_bytes <= 16 * 1024 * 1024,
        "remote assignment exceeds worker limits"
    );
    invocation.validate()
}

pub(crate) async fn upload(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    invocation: &Invocation,
) -> Result<()> {
    let mut banner = [0; HELLO.len()];
    from.read_exact(&mut banner).await.map_err(|_| {
        anyhow::anyhow!("check the approved SSH alias, host key and airstrike-worker installation")
    })?;
    ensure!(banner == HELLO, "incompatible AirStrike worker");
    let request = Request {
        source: invocation.source_dir.is_some(),
        product: invocation.product_dir.is_some(),
        program: invocation.program.clone(),
        args: invocation.args.clone(),
        timeout: invocation.timeout,
        cwd: invocation.cwd.clone(),
        inputs: invocation.inputs.clone(),
        outputs: invocation.outputs.clone(),
        max_bytes: invocation.max_bytes,
        env: invocation.env.clone(),
    };
    write_json(to, &request, MAX_HEADER).await?;
    transfer::send(to, &invocation.test_dir).await?;
    if let Some(source) = &invocation.source_dir {
        transfer::send(to, source).await?;
    }
    if let Some(product) = &invocation.product_dir {
        transfer::send(to, product).await?;
    }
    to.flush().await?;
    Ok(())
}

pub(crate) async fn receive(
    from: &mut (impl AsyncRead + Unpin),
    root: &Path,
) -> Result<Invocation> {
    let request: Request = read_json(from, MAX_HEADER).await?;
    let tests = root.join("tests");
    let source = request.source.then(|| root.join("source"));
    let product = request.product.then(|| root.join("product"));
    transfer::receive(from, &tests).await?;
    if let Some(path) = &source {
        transfer::receive(from, path).await?;
    }
    if let Some(path) = &product {
        transfer::receive(from, path).await?;
    }
    let mut command = Invocation::new(
        tests,
        source,
        request.program,
        request.args,
        request.timeout,
    );
    command.product_dir = product;
    command.cwd = request.cwd;
    command.inputs = request.inputs;
    command.outputs = request.outputs;
    command.max_bytes = request.max_bytes;
    command.env = request.env;
    validate(&command)?;
    ensure!(
        from.read_u8().await? == START,
        "expected start authorization"
    );
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn pytest(path: &Path) -> Invocation {
        Invocation::new(
            path.into(),
            None,
            "pytest".into(),
            vec![],
            Duration::from_secs(10),
        )
    }

    #[test]
    fn refuse_private_files_in_command_metadata() -> Result<()> {
        let tests = tempdir()?;
        let mut spec = pytest(tests.path());
        spec.inputs.insert(".env".into(), "example".into());
        assert!(validate(&spec).is_err());
        spec.inputs.clear();
        spec.outputs.push("credentials.json".into());
        assert!(validate(&spec).is_err());
        spec.outputs[0] = "junit.xml".into();
        validate(&spec)
    }

    #[tokio::test]
    async fn interrupted_upload_cannot_start_the_worker() -> Result<()> {
        let tests = tempdir()?;
        let spec = pytest(tests.path());
        let mut data = Vec::new();
        let mut banner = HELLO;
        upload(&mut banner, &mut data, &spec).await?;
        let target = tempdir()?;
        assert!(
            receive(&mut &data[..], target.path()).await.is_err(),
            "a complete snapshot without START must never launch a test"
        );
        Ok(())
    }
}
