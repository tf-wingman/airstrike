//! Invoked by the SSH transport for one test collection or execution.
#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    airstrike_remote::worker().await
}
