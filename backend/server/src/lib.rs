//! AirStrike service and execution supervision.

pub mod agents;
pub mod api;
pub mod artifacts;
pub mod auth;
pub mod config;
pub mod discovery;
pub mod dispatcher;
mod edit;
pub use edit::validate_edit;
pub mod incidents;
mod launch;
pub use launch::{prepare_run, prepare_run_with_bindings, preview, preview_with_bindings};
pub mod registry;
pub mod service;

#[cfg(test)]
#[path = "../../storage/tests/common/mod.rs"]
mod storage_test;
pub mod web;
