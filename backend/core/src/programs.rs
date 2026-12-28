//! Provide the immutable Program catalog and controlled Target extensions.

#[cfg(test)]
mod acceptance;

mod bindings;
pub use bindings::{validate_lineage, validate_programs};

mod catalog;
pub use catalog::{catalog, catalog_digest, starter_instructions};

mod collector;
pub use collector::collect;

mod parser;
pub use parser::{json_present, parse, valid_data};

mod recovery;
pub use recovery::retry_limit;

mod report;
pub use report::render;

mod template;
pub use template::{Heading, heading};

use airstrike_model::{Definition, Program, ProgramKind};
use serde::de::DeserializeOwned;

/// Select by kind only for roles with one binding per Target.
fn active(def: &Definition, kind: ProgramKind) -> Result<Option<&Program>, String> {
    let mut matches = def.programs.iter().filter(|p| p.active && p.kind == kind);
    let first = matches.next();
    if matches.next().is_some() {
        return Err(format!("Only one {kind} can be active"));
    }
    Ok(first)
}

/// Every extension accepts a small, strictly typed JSON object. Serde also
/// accepts struct fields by position in arrays, which this API disallows.
fn decode<T: DeserializeOwned>(program: &Program) -> Result<T, String> {
    if program.content.len() > 16 * 1024 || !program.content.trim_start().starts_with('{') {
        return Err(format!(
            "Program {} requires a JSON object up to 16 KiB",
            program.key
        ));
    }
    serde_json::from_str(&program.content).map_err(|e| {
        format!(
            "Invalid {} configuration for {} at line {}, column {}",
            program.kind,
            program.key,
            e.line(),
            e.column()
        )
    })
}
