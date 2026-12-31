//! Product analysis through draft implementation, and review after a run.
//! The worker can return a proposal. Only the server can write the proposal.
mod api;
mod checkpoints;
mod input;
mod proposal;
mod state;
mod store;
mod worker;

pub(crate) use api::{on_report, routes};
pub(crate) use worker::{Registry, start};

#[cfg(test)]
mod db_tests;
