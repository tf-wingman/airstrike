//! Compile versioned definitions into reproducible, scoped launch plans.

mod assignments;
mod configurations;
mod dependencies;
mod hosts;
mod identity;
mod limits;
mod obligations;
mod pairwise;
mod parameters;
mod policy;
mod scope;
mod subset;

pub use configurations::Configurations;
pub use hosts::Inventory;
pub use identity::plan_digest;
pub use limits::{
    MAX_ASSIGNMENTS, MAX_OBLIGATIONS, MAX_TRIAL_CHECKS, MAX_TRIALS, MAX_TRIALS_PER_ASSIGNMENT,
    check_limits,
};
pub use obligations::Matrix;
pub use pairwise::pairwise;
pub use parameters::{expand, expand_text};
pub use policy::CoverageSelection;
pub use scope::{Selection, resolve_scope};
pub use subset::subset;

/// Pin both the compilation rules and the immutable Program implementations.
pub fn compiler() -> String {
    format!("airstrike-planner/v1@{}", crate::programs::catalog_digest())
}
