//! Source observations for one authorized product snapshot. The caller records
//! the product, repository and revision. No record implies runtime verification.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

mod companions;
mod existing;
mod paths;
mod redact;
mod scan;
mod surface;

pub use paths::{ExecutionScope, credential_path};
pub use redact::redact;
pub use scan::{excerpt, scan};

/// Paths and globs are relative to the snapshot root. Denials take precedence.
/// A blind pass is independent of the product's existing tests.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub blind: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub max_files: usize,
    pub max_file_bytes: usize,
    pub max_total_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            blind: true,
            include: Vec::new(),
            exclude: Vec::new(),
            max_files: 150_000,
            max_file_bytes: 2 * 1024 * 1024,
            max_total_bytes: 512 * 1024 * 1024,
        }
    }
}

/// Keep omissions with the index so that filtering a prompt cannot erase them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Inventory {
    pub version: u32,
    pub blind: bool,
    pub files: Vec<SourceFile>,
    pub surfaces: Vec<Surface>,
    pub symbols: Vec<Symbol>,
    pub tests: Vec<ExistingTest>,
    pub companions: Vec<Companion>,
    pub gaps: Vec<Gap>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            version: 1,
            blind: true,
            files: Vec::new(),
            surfaces: Vec::new(),
            symbols: Vec::new(),
            tests: Vec::new(),
            companions: Vec::new(),
            gaps: Vec::new(),
        }
    }
}

impl Inventory {
    /// Split the full operation index without dropping the final partial batch.
    pub fn batches(&self, size: usize) -> Result<Vec<&[Surface]>> {
        ensure!(size > 0, "batch size must be positive");
        Ok(self.surfaces.chunks(size).collect())
    }
}

/// An indexed file. All paths use '/' and all line numbers start at 1.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceFile {
    pub path: String,
    pub kind: String,
    pub language: String,
    pub bytes: usize,
    pub lines: usize,
    pub digest: String,
}

/// A candidate product operation. Alias and caller links come from source only.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Surface {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub symbol: String,
    pub aliases: Vec<String>,
    pub callers: Vec<String>,
    pub path: String,
    pub line: usize,
    pub evidence: String,
}

/// A declaration for follow-up reads. An internal helper is not an operation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: usize,
}

/// A candidate test from static analysis. Native IDs require runner collection.
/// Checks and methods are observations, never coverage claims.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExistingTest {
    pub id: String,
    pub native_id: String,
    pub runner: String,
    pub fixtures: Vec<String>,
    pub checks: Vec<String>,
    pub variants: Vec<String>,
    pub methods: Vec<String>,
    pub limits: Vec<String>,
    pub path: String,
    pub line: usize,
    pub evidence: String,
}

/// An external suite reference. Discovery never connects to the remote.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Companion {
    pub reference: String,
    pub owner: String,
    pub access: String,
    pub path: String,
    pub line: usize,
    pub evidence: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gap {
    pub path: String,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_options_keep_discovery_blind() {
        let opts: Options = serde_json::from_str(r#"{"include":["src"]}"#).unwrap();
        assert!(opts.blind);
        assert!(serde_json::from_str::<Options>(r#"{"exlude":["private"]}"#).is_err());
    }

    #[test]
    fn batches_partition_all_candidates_in_input_order() {
        let mut index = Inventory::default();
        assert!(index.batches(0).is_err());
        assert!(index.batches(2).unwrap().is_empty());
        index.surfaces = (1..=5)
            .map(|line| Surface {
                line,
                ..Surface::default()
            })
            .collect();
        let batches = index.batches(2).unwrap();
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[2][0].line, 5);
        assert_eq!(
            batches
                .into_iter()
                .flatten()
                .map(|s| s.line)
                .collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
    }
}
