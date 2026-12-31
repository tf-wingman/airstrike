//! AirStrike application server.
pub mod config;
mod errors;
pub use errors::{Error, Result};
mod app;
mod assets;
mod chat;
mod profile;
mod projects;
mod runs;
mod schedules;
mod workflows;
pub use app::App;
pub use profile::Profile;
pub use projects::{Budget, Input, Project, Settings};

/// A single API surface, with separate permissions for edits, reviews and execution.
pub fn routes() -> axum::Router<App> {
    projects::routes()
        .merge(assets::routes())
        .merge(chat::routes())
        .merge(workflows::routes())
        .merge(runs::routes())
        .merge(schedules::routes())
        .route(
            "/api/profile",
            axum::routing::get(profile::get_profile).patch(profile::update),
        )
}

/// Reconcile interrupted work before allowing any due schedules to dispatch.
pub async fn start_workers(app: &App) -> anyhow::Result<()> {
    chat::start(app.clone()).await?;
    workflows::start(app.clone()).await?;
    runs::start(app.clone()).await?;
    schedules::start(app.clone()).await
}
#[cfg(test)]
mod api_tests;
mod http;
pub use http::{lan_workspace, workspace};
