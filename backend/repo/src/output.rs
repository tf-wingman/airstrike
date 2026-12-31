//! Run artifacts stay local, under the test checkout's ignored runs directory.
use super::*;
use std::io::Read;

const READ_LIMIT: u64 = 64 * 1024 * 1024;

impl Repo {
    /// Create or reopen an ignored run directory for the executor.
    pub fn output_dir(&self, run_id: &str) -> Result<PathBuf> {
        let path = run_path(run_id)?;
        let git = checkout(&self.tests)?;
        edit::no_tracked_runs(&git)?;
        local::file(&self.tests, ".gitignore")?.context("missing run exclusion")?;
        ensure!(
            git.is_path_ignored("runs/")?,
            "run output must be ignored by Git"
        );
        local::folder(&self.tests, &path, true)
    }

    /// Save new evidence atomically. A retry may write the same bytes.
    /// Use a new attempt or correction path to change the evidence.
    pub fn write_output(&self, run_id: &str, relative_path: &str, bytes: &[u8]) -> Result<()> {
        validate_output(relative_path)?;
        let dir = self.output_dir(run_id)?;
        if let Some(file) = local::file(&dir, relative_path)? {
            let mut previous = fs::File::open(file)?;
            ensure!(
                previous.metadata()?.len() == bytes.len() as u64,
                "evidence already exists"
            );
            let mut buffer = [0; 8192];
            for chunk in bytes.chunks(buffer.len()) {
                let part = &mut buffer[..chunk.len()];
                previous.read_exact(part)?;
                ensure!(part == chunk, "evidence already exists");
            }
        } else {
            local::temporary(&dir, relative_path, bytes)?
                .persist_noclobber(dir.join(relative_path))?;
        }
        Ok(())
    }

    /// Read up to 64 MiB without creating a run or following links.
    pub fn read_output(&self, run_id: &str, relative_path: &str) -> Result<Vec<u8>> {
        validate_output(relative_path)?;
        checkout(&self.tests)?;
        let dir = local::folder(&self.tests, &run_path(run_id)?, false)?;
        let path = local::file(&dir, relative_path)?.context("missing evidence")?;
        let file = fs::File::open(path)?;
        ensure!(
            file.metadata()?.len() <= READ_LIMIT,
            "evidence too large to display"
        );
        let mut bytes = Vec::new();
        file.take(READ_LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= READ_LIMIT,
            "evidence too large to display"
        );
        Ok(bytes)
    }
}

fn run_path(id: &str) -> Result<PathBuf> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "invalid run ID"
    );
    Ok(Path::new("runs").join(id))
}

fn validate_output(path: &str) -> Result<()> {
    ensure!(
        relative(path) && !path.split('/').any(|part| part.starts_with('.')),
        "invalid evidence path"
    );
    Ok(())
}
