//! Compile versioned definitions into reproducible, scoped launch plans.

mod identity;
mod limits;
mod parameters;

pub use identity::plan_digest;
pub use limits::{
    MAX_ASSIGNMENTS, MAX_TRIAL_CHECKS, MAX_TRIALS, MAX_TRIALS_PER_ASSIGNMENT, check_limits,
};
pub use parameters::{expand, expand_text};
