//! Run from the installation root. Credentials stay in conf/airstrike.conf.
use airstrike::{App, config::Config, workspace};
use anyhow::{Context, Result};
use std::net::Ipv4Addr;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("airstrike=info")
        .init();
    let root = std::env::current_dir()?;
    let settings = Config::load(&root)?;
    let address = (Ipv4Addr::LOCALHOST, settings.port);
    let listener = TcpListener::bind(address)
        .await
        .context("Cannot bind the local port in conf/airstrike.conf")?;
    let app = App::start(&root, settings).await?;
    airstrike::start_workers(&app).await?;
    tracing::info!(
        "AirStrike is listening at http://{}:{}",
        address.0,
        address.1
    );
    axum::serve(listener, workspace(app.clone()))
        .with_graceful_shutdown(shutdown())
        .await?;
    app.drain_runs().await;
    Ok(())
}

async fn shutdown() {
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM");
    tokio::select! {
        _=tokio::signal::ctrl_c()=>{},
        _=term.recv()=>{},
    }
}
