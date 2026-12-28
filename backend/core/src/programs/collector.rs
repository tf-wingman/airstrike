use super::{active, decode};
use airstrike_model::{Definition, Observation, ObservationState, ProgramKind};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Evidence {
    Stdout,
    Stderr,
    Data,
    ExitCode,
    HttpStatus,
    Files,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Collector {
    require: Vec<Evidence>,
    steps: Vec<String>,
}

impl Collector {
    pub(super) fn validate(&self, def: &Definition) -> Result<(), String> {
        let mut seen = HashSet::new();
        if self.require.iter().any(|field| !seen.insert(field)) {
            return Err("Collector has duplicate requirements".into());
        }
        if self.steps.is_empty() {
            return Ok(());
        }
        let mut steps: HashSet<_> = def
            .cases
            .iter()
            .flat_map(|c| &c.steps)
            .map(|s| s.key.as_str())
            .collect();
        if self.steps.iter().any(|key| !steps.remove(key.as_str())) {
            return Err("Collector refers to an unknown or repeated step".into());
        }
        Ok(())
    }

    fn require_outputs(&self, obs: &Observation) -> Result<(), String> {
        if !self.steps.is_empty() && !self.steps.contains(&obs.step) {
            return Ok(());
        }
        for item in &self.require {
            let (name, missing) = match item {
                Evidence::Stdout => ("stdout", obs.stdout.is_empty()),
                Evidence::Stderr => ("stderr", obs.stderr.is_empty()),
                Evidence::Data => ("worker data", obs.data.is_null()),
                Evidence::ExitCode => ("exit code", obs.exit_code.is_none()),
                Evidence::HttpStatus => ("HTTP status", obs.http_status.is_none()),
                Evidence::Files => ("artifact", obs.files.is_empty()),
            };
            if missing {
                return Err(format!("Collector did not receive required {name}"));
            }
        }
        Ok(())
    }
}

/// Core storage verifies the bytes. This hook verifies the resulting manifest
/// and can require extra evidence without replacing or omitting any receipt.
pub fn collect(def: &Definition, obs: &Observation) -> Result<(), String> {
    let mut ids = HashSet::new();
    for file in &obs.files {
        if file.id.is_nil()
            || !ids.insert(file.id)
            || file.digest.len() != 64
            || !file.digest.bytes().all(|c| c.is_ascii_hexdigit())
            || file.name.trim().is_empty()
            || file.media_type.trim().is_empty()
        {
            return Err("Invalid or duplicate artifact in the evidence manifest".into());
        }
    }
    // Preparation receipts and interrupted work have separate requirements.
    if obs.state != ObservationState::Completed || obs.step.starts_with('_') {
        return Ok(());
    }
    if let Some(program) = active(def, ProgramKind::Collector)? {
        let collector = decode::<Collector>(program)?;
        collector.validate(def)?;
        collector.require_outputs(obs)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Artifact, Program, Step, TestCase};
    use uuid::Uuid;

    #[test]
    fn required_evidence_is_scoped_and_zero_exit_is_present() {
        let def = Definition {
            programs: vec![Program {
                active: true,
                content: r#"{"steps":["start"],"require":["stdout","exit_code"]}"#.into(),
                ..Default::default()
            }],
            cases: vec![TestCase {
                steps: vec![Step {
                    key: "start".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut obs = Observation {
            step: "stop".into(),
            ..Default::default()
        };
        collect(&def, &obs).unwrap();
        obs.step = "start".into();
        assert!(collect(&def, &obs).unwrap_err().contains("stdout"));
        obs.stdout = "ready".into();
        assert!(collect(&def, &obs).unwrap_err().contains("exit code"));
        assert_eq!(obs.stdout, "ready");
        obs.exit_code = Some(0);
        collect(&def, &obs).unwrap();
    }

    #[test]
    fn even_the_default_rejects_duplicate_or_incomplete_manifests() {
        let file = Artifact {
            id: Uuid::now_v7(),
            name: "result.txt".into(),
            media_type: "text/plain".into(),
            digest: "0".repeat(64),
            bytes: 1,
        };
        let mut obs = Observation {
            files: vec![file.clone()],
            ..Default::default()
        };
        let def = Definition::default();
        collect(&def, &obs).unwrap();
        obs.files.push(file);
        assert!(collect(&def, &obs).is_err());
        obs.files.pop();
        obs.files[0].digest.clear();
        assert!(collect(&def, &obs).is_err());
    }
}
