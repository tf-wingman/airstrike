//! Run from the installation root. Credentials stay in conf/airstrike.conf.
use airstrike::{App, config::Config, lan_workspace, workspace};
use anyhow::{Context, Result};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("airstrike=info")
        .init();
    let root = std::env::current_dir()?;
    let settings = Config::load(&root)?;
    let local = TcpListener::bind((Ipv4Addr::LOCALHOST, settings.port))
        .await
        .context("Cannot bind the local port in conf/airstrike.conf")?;
    let lan = if let Some(ip) = settings.lan_ip {
        let address = SocketAddrV4::new(ip, settings.port);
        let listener = TcpListener::bind(address).await.with_context(|| {
            format!("Cannot bind {address}. Check lan_ip in conf/airstrike.conf")
        })?;
        Some((listener, address))
    } else {
        None
    };
    let app = App::start(&root, settings).await?;
    airstrike::start_workers(&app).await?;
    let local = serve(local, workspace(app.clone()));
    if let Some((listener, address)) = lan {
        let remote = serve(listener, lan_workspace(app.clone(), address));
        tokio::try_join!(local, remote)?;
    } else {
        local.await?;
    }
    app.drain_runs().await;
    Ok(())
}

async fn serve(listener: TcpListener, router: axum::Router) -> std::io::Result<()> {
    tracing::info!(
        "AirStrike is listening at http://{}",
        listener.local_addr()?
    );
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await
}

async fn shutdown() {
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM");
    tokio::select! {
        _=tokio::signal::ctrl_c()=>{},
        _=term.recv()=>{},
    }
}
