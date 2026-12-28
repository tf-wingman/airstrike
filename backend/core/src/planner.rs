//! Compile versioned definitions into reproducible, scoped launch plans.

mod identity;
mod parameters;

pub use identity::plan_digest;
pub use parameters::{expand, expand_text};
