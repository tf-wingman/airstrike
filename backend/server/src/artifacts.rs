//! Persist immutable evidence outside the repository.

#[cfg(unix)]
mod local;
#[cfg(unix)]
mod object;
#[cfg(unix)]
pub use local::ArtifactStore;

#[cfg(not(unix))]
#[derive(Clone)]
pub enum ArtifactStore {}

#[cfg(not(unix))]
impl ArtifactStore {
    pub fn new(_: std::path::PathBuf) -> anyhow::Result<Self> {
        anyhow::bail!("The local evidence store requires a Unix server")
    }
}
