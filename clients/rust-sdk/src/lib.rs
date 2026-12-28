//! Shared AirStrike Rust client SDK.
//!
//! API records come from the same crate as the server. Keep untrusted logs and
//! provider text inert in native clients with [display_text].

pub use airstrike_model as model;

mod display;
pub use display::display_text;
mod theme;
pub use theme::{Palette, Theme};
mod error;
pub use error::Error;
mod credentials;
pub use credentials::token_from_env;
mod client;
pub use client::{Client, DEFAULT_URL};
mod inspection;
mod run;
mod target;
pub use inspection::{EventQuery, LogQuery, ReportFormat};
mod light;
pub use light::{Light, light, verdict_light};
mod matrix;
pub use matrix::{MatrixCell, matrix_cells, preview_cells};
mod chat;
