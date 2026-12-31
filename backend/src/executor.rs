use serde::{Deserialize, Serialize};
use std::{env, io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub status: String,
    pub summary: String,
    pub evidence: String,
    pub revision: String,
    #[serde(default)]
    pub facts: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl Observation {
    pub fn blocked(summary: &str) -> Self {
        Self {
            status: "blocked".into(),
            summary: summary.into(),
            evidence: String::new(),
            revision: String::new(),
            facts: Default::default(),
        }
    }

    fn valid(&self) -> bool {
        matches!(self.status.as_str(), "passed" | "failed" | "blocked")
            && !self.summary.trim().is_empty()
            && !self.summary.contains('\0')
            && !self.evidence.contains('\0')
            && !self.revision.contains('\0')
            && self
                .facts
                .values()
                .flat_map(|row| row.values())
                .all(|v| v.len() <= 512 && !v.chars().any(char::is_control))
    }
}

// Keep the leader unreaped while reading the pipes. A cancelled wait or a
// descendant holding a pipe open must also stop the rest of the process group.
struct ProcessGroup(libc::pid_t);

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // SAFETY: This group was freshly created for the child by process_group(0).
        unsafe { libc::killpg(self.0, libc::SIGKILL) };
    }
}

async fn read_pipe(pipe: impl AsyncRead + Unpin, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.take(limit + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("runner output exceeded the size limit"));
    }
    Ok(bytes)
}

async fn run(directory: &Path, case: &str, host: &str) -> io::Result<Observation> {
    let mut command = Command::new("python3");
    command
        .current_dir(directory)
        .args(["-I", "-B", "runner.py", case, host])
        .process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear();
    for key in [
        "PATH",
        "HOME",
        "SSH_AUTH_SOCK",
        "LANG",
        "LC_ALL",
        "RUSTUP_HOME",
        "CARGO_HOME",
        "CARGO_TARGET_DIR",
        "AIRSTRIKE_SOURCE",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    let mut child = command.spawn()?;
    let group = ProcessGroup(child.id().unwrap() as libc::pid_t);
    // Drain both concurrently. Only the structured observation is reportable.
    let (output, _) = tokio::try_join!(
        read_pipe(child.stdout.take().unwrap(), 128 * 1024),
        read_pipe(child.stderr.take().unwrap(), 32 * 1024),
    )?;
    let exit = child.wait().await?;
    std::mem::forget(group); // The leader has been reaped. Its PID can be reused.
    if !exit.success() {
        return Ok(Observation::blocked(&format!(
            "Runner stopped with {exit}."
        )));
    }
    match serde_json::from_slice::<Observation>(&output) {
        Ok(result) if result.valid() => Ok(result),
        _ => Ok(Observation::blocked(
            "Runner returned an invalid observation.",
        )),
    }
}

pub async fn execute(directory: &Path, case: &str, host: &str, seconds: u64) -> Observation {
    match timeout(Duration::from_secs(seconds), run(directory, case, host)).await {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => Observation::blocked(&format!("Could not run test: {err}.")),
        Err(_) => Observation::blocked(&format!("Test exceeded its {seconds}s time limit.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    async fn fixture(script: &str, seconds: u64) -> Observation {
        let dir = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("runner.py"), script).unwrap();
        let result = execute(&dir, "example", "local", seconds).await;
        fs::remove_dir_all(dir).unwrap();
        result
    }

    #[tokio::test]
    async fn reports_assertion_failures_from_the_runner() {
        let result = fixture(
            r#"
import json, os, sys
assert sys.argv[1:] == ["example", "local"]
assert "PGPASSWORD" not in os.environ and "DATABASE_URL" not in os.environ
print(json.dumps(dict(status="failed", summary="Mismatch", evidence="0 != 1", revision="v1")))
"#,
            5,
        )
        .await;
        assert_eq!(result.status, "failed");
        assert_eq!(result.evidence, "0 != 1");
    }

    #[tokio::test]
    async fn blocks_unusable_results() {
        for script in [
            "raise SystemExit(1)",
            "print('passed')",
            r#"print('{"status":"ok","summary":"OK","revision":"","evidence":""}')"#,
            r#"print('{"status":"passed","summary":" ","revision":"","evidence":""}')"#,
            r#"print(r'{"status":"passed","summary":"OK","revision":"","evidence":"\u0000"}')"#,
        ] {
            assert_eq!(fixture(script, 5).await.status, "blocked");
        }
        let result = fixture("print('x' * 200000)", 5).await;
        assert!(result.summary.contains("size limit"));
    }

    #[tokio::test]
    async fn deadline_covers_a_descendant_holding_output_open() {
        let result = fixture("import os, time\nif os.fork() == 0: time.sleep(10)", 1).await;
        assert_eq!(result.status, "blocked");
        assert!(result.summary.contains("time limit"));
    }
}
