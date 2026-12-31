//! Versioned choices for product assessment and test design. No runtime catalog edits.

mod questions;

pub use questions::{QUESTIONS, Question, question};

/// Saved designs pin testing and implementation rules to this catalog revision.
pub const VERSION: u32 = 1;
