//! Versioned choices for product assessment and test design. No runtime catalog edits.

mod catalog;
mod pairwise;
mod property;
mod questions;
mod validation;

pub use catalog::{
    IMPLEMENTATIONS, Implementation, METHODS, Method, catalog, implementation, implementations_for,
    method,
};
pub use pairwise::{pairwise_coverage, pairwise_selection};
pub use property::property_coverage;
pub use questions::{QUESTIONS, Question, question};
pub use validation::{validate, validate_variants};

/// Saved designs pin testing and implementation rules to this catalog revision.
pub const VERSION: u32 = 1;
