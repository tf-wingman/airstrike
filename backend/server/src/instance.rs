//! One API owner reconciles in-flight provider sessions on this installation.
//! Per-Target leases still fence worker dispatch and database writes.

use airstrike_server::{api, config::Config, service::Service, web};
use anyhow::{Context, Result, ensure};
use sqlx::{Connection, PgConnection};
use std::{fs::File, path::Path, time::Duration};
use tokio::{net::TcpListener, time::timeout};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::{filter::Targets, prelude::*};

// Only application warnings belong on the operator console. Do not enable
// request tracing or dependency diagnostics that may include private data.
fn warnings() -> Targets {
    Targets::new().with_target("airstrike_server", tracing::Level::WARN)
}

pub(super) fn lock_state(data: &Path) -> Result<File> {
    let handle = File::open(data)?;
    handle
        .try_lock()
        .context("Another AirStrike service owns this data directory")?;
    Ok(handle)
}

pub(super) async fn lock_database(url: &str) -> Result<PgConnection> {
    let mut connection = PgConnection::connect(url)
        .await
        .map_err(|_| anyhow::anyhow!("Cannot connect to the configured PostgreSQL service"))?;
    let acquired: bool = sqlx::query_scalar(
        "SELECT pg_try_advisory_lock(hashtextextended('airstrike.service.v1', 0))",
    )
    .fetch_one(&mut connection)
    .await?;
    ensure!(acquired, "Another AirStrike service owns this database");
    Ok(connection)
}

pub(super) async fn monitor(connection: &mut PgConnection) -> Result<()> {
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        timeout(Duration::from_secs(5), connection.ping())
            .await
            .context("Timed out checking database ownership")?
            .context("Lost service ownership connection")?;
    }
}

async fn stop_signal() -> Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result=tokio::signal::ctrl_c()=>result?,
            _=terminate.recv()=>{},
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    Ok(())
}

pub async fn serve(config: &Config, url: &str) -> Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(std::io::stderr),
        )
        .with(warnings())
        .try_init()?;
    let _directory = lock_state(&config.data_dir)?;
    let mut lease = lock_database(url).await?;
    let public = config
        .web_dir
        .as_deref()
        .map(web::bundle)
        .transpose()
        .context("Build the SPA or remove web_dir to serve only the API")?;
    let service = Service::connect(config, url).await?;
    let mut router = api::router(service.clone()).layer(web::cors(&config.origins)?);
    if let Some(web) = public {
        router = router.merge(web.with_state(service.auth.clone()))
    }
    let listener = TcpListener::bind(config.listen)
        .await
        .context("Cannot open HTTP listener")?;
    service.recover().await?;
    println!("AirStrike listening on http://{}", listener.local_addr()?);
    let shutdown = CancellationToken::new();
    let http = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown.clone().cancelled_owned())
        .into_future();
    tokio::pin!(http);
    let exit = tokio::select! {
        result=&mut http=>{
            service.shutdown().await;
            return result.context("HTTP service stopped");
        }
        result=monitor(&mut lease)=>result,
        result=stop_signal()=>result,
    };
    shutdown.cancel();
    let drained = timeout(Duration::from_secs(30), http).await;
    service.shutdown().await;
    exit?;
    drained.context("HTTP connections failed to drain")??;
    lease.close().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_stay_scoped_to_operator_warnings() {
        let filter = warnings();
        assert!(filter.would_enable("airstrike_server::dispatcher", &tracing::Level::WARN));
        assert!(filter.would_enable("airstrike_server::agents", &tracing::Level::ERROR));
        assert!(!filter.would_enable("airstrike_server::api", &tracing::Level::INFO));
        assert!(!filter.would_enable("sqlx::query", &tracing::Level::ERROR));
    }

    #[test]
    #[cfg(unix)]
    fn state_ownership_excludes_a_second_instance() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let lock = lock_state(dir.path())?;
        assert!(lock_state(dir.path()).is_err());
        drop(lock);
        lock_state(dir.path())?;
        Ok(())
    }

    #[tokio::test]
    async fn service_and_migration_logins_exclude_each_other() -> Result<()> {
        let Ok(runtime) = std::env::var("AIRSTRIKE_TEST_DATABASE_URL") else {
            return Ok(());
        };
        let migration = std::env::var("AIRSTRIKE_TEST_MIGRATION_URL")?;
        let service = lock_database(&runtime).await?;
        assert!(lock_database(&migration).await.is_err());
        service.close().await?;
        let owner = lock_database(&migration).await?;
        assert!(lock_database(&runtime).await.is_err());
        airstrike_storage::Store::migrate_session(owner).await?;
        lock_database(&runtime).await?.close().await?;
        Ok(())
    }
}
