//! AirStrike application server.
pub mod config;
mod errors;
pub use errors::{Error, Result};
mod app;
mod assets;
mod profile;
mod projects;
pub use app::App;
pub use profile::Profile;
pub use projects::{Budget, Input, Project, Settings};

/// Product metadata is independent of agent start and campaign permissions.
pub fn routes() -> axum::Router<App> {
    projects::routes().merge(assets::routes()).route(
        "/api/profile",
        axum::routing::get(profile::get_profile).patch(profile::update),
    )
}
#[cfg(test)]
mod api_tests;
mod http;
pub use http::workspace;
