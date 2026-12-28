use super::{active, decode};
use airstrike_model::{Definition, ProgramKind};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Recovery {
    max_retries: u32,
    cases: Vec<String>,
}

impl Recovery {
    pub(super) fn validate(&self, def: &Definition) -> Result<(), String> {
        if self.max_retries > 3 || (self.max_retries > 0 && self.cases.is_empty()) {
            return Err("Recovery permits up to 3 retries and requires explicit case keys".into());
        }
        let mut keys: HashSet<_> = def.cases.iter().map(|c| c.key.as_str()).collect();
        if self.cases.iter().any(|k| !keys.remove(k.as_str())) {
            return Err("Recovery refers to a missing or repeated case".into());
        }
        Ok(())
    }
}

/// Return additional attempts allowed by the frozen procedure. The Executor
/// must still establish that retrying is safe for this particular failure.
pub fn retry_limit(def: &Definition, case_key: &str) -> u32 {
    let Ok(Some(program)) = active(def, ProgramKind::Recovery) else {
        return 0;
    };
    let Ok(config) = decode::<Recovery>(program) else {
        return 0;
    };
    if config.validate(def).is_ok() && config.cases.iter().any(|k| k == case_key) {
        config.max_retries
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Program, TestCase};

    fn procedure(content: &str) -> Definition {
        Definition {
            cases: vec![TestCase {
                key: "read".into(),
                ..Default::default()
            }],
            programs: vec![Program {
                key: "retry_reads".into(),
                kind: ProgramKind::Recovery,
                content: content.into(),
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn retries_are_zero_unless_the_frozen_procedure_names_the_case() {
        let mut def = procedure(r#"{"cases":["read"],"max_retries":2}"#);
        assert_eq!(retry_limit(&def, "read"), 2);
        assert_eq!(retry_limit(&def, "write"), 0);
        def.programs[0].active = false;
        assert_eq!(retry_limit(&def, "read"), 0);
        def.programs.clear();
        assert_eq!(retry_limit(&def, "read"), 0);
    }

    #[test]
    fn invalid_or_ambiguous_procedures_never_allow_retries() {
        for content in [
            r#"{"max_retries":3}"#,
            r#"{"max_retries":1,"cases":["read","missing"]}"#,
            r#"{"max_retries":4,"cases":["read"]}"#,
            r#"{"max_retries":1,"cases":["read"],"force":true}"#,
            r#"[1,["read"]]"#,
            r#"{"max_retries":1,"max_retries":2,"cases":["read"]}"#,
        ] {
            assert_eq!(retry_limit(&procedure(content), "read"), 0);
        }
        let mut def = procedure(r#"{"cases":["read"],"max_retries":1}"#);
        def.programs.push(def.programs[0].clone());
        assert_eq!(retry_limit(&def, "read"), 0);
    }
}
