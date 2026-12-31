//! Turn a frozen case design into native tests. The writer never runs them.

mod assignment;
mod cargo;
mod playwright;
pub mod prompt;
pub mod proposal;
pub mod render;
pub mod reporting;

pub use assignment::Assignment;

#[cfg(all(test, target_os = "linux"))]
mod native_tests;
