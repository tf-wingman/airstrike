use crate::{QUESTIONS, VERSION};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

/// A test selection technique, independent of the runner and release purpose.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Method {
    pub id: String,
    pub version: u32,
    pub title: String,
    pub applicability: String,
    pub instructions: String,
    pub required: Vec<String>,
    pub example: Value,
}

/// A test boundary and the evidence its native tools can provide.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Implementation {
    pub id: String,
    pub version: u32,
    pub title: String,
    pub boundaries: Vec<String>,
    pub methods: Vec<String>,
    pub observations: Vec<String>,
    pub tools: String,
    pub fixtures: String,
    pub collection: String,
    pub execution: String,
    pub evidence: String,
    pub cleanup: String,
}

pub static METHODS: LazyLock<Vec<Method>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("methods.json")).expect("invalid method catalog")
});

pub static IMPLEMENTATIONS: LazyLock<Vec<Implementation>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("implementations.json"))
        .expect("invalid implementation catalog")
});

/// Return the same definitions used to validate the designer's choices.
pub fn catalog() -> Value {
    json!({
        "version": VERSION,
        "questions": *QUESTIONS,
        "methods": *METHODS,
        "implementations": *IMPLEMENTATIONS
    })
}

pub fn method(id: &str) -> Option<&'static Method> {
    METHODS.iter().find(|entry| entry.id == id)
}

pub fn implementation(id: &str) -> Option<&'static Implementation> {
    IMPLEMENTATIONS.iter().find(|entry| entry.id == id)
}

/// Filter supported combinations before considering target availability.
/// An empty list identifies a capability gap.
pub fn implementations_for(id: &str, observations: &[&str]) -> Result<Vec<&'static str>> {
    ensure!(method(id).is_some(), "unknown testing method {id}");
    Ok(IMPLEMENTATIONS
        .iter()
        .filter(|entry| {
            entry.methods.iter().any(|m| m == id)
                && observations
                    .iter()
                    .all(|o| entry.observations.iter().any(|v| v == o))
        })
        .map(|entry| entry.id.as_str())
        .collect())
}
