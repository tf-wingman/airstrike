//! Turn a frozen case design into native tests. The writer never runs them.

mod assignment;
pub mod proposal;
pub mod render;

pub use assignment::Assignment;

#[cfg(all(test, target_os = "linux"))]
mod native_tests;
