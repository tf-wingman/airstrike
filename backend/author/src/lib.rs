//! Turn a frozen case design into native tests. The writer never runs them.

mod assignment;
mod cargo;
mod playwright;
mod prior;
mod prompt;
mod proposal;
mod render;
mod reporting;
mod selection;
mod stage;
pub use stage::implement;

pub use assignment::Assignment;

#[cfg(all(test, target_os = "linux"))]
mod native_tests;
