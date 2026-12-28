use super::{
    Heading, active, catalog, collector::Collector, decode, parser::Parser, recovery::Recovery,
};
use crate::validation::valid_key;
use airstrike_model::{Definition, Program, ProgramKind, Run};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashSet};

/// Share selector indexes across active Programs and drafts in this revision.
/// Targets that do not scope their policies incur no inventory scans.
pub(super) struct Selectors<'a> {
    def: &'a Definition,
    steps: OnceCell<HashSet<&'a str>>,
    cases: OnceCell<HashSet<&'a str>>,
}

impl<'a> Selectors<'a> {
    pub(super) fn new(def: &'a Definition) -> Self {
        Self {
            def,
            steps: OnceCell::new(),
            cases: OnceCell::new(),
        }
    }

    pub(super) fn valid_steps(&self, keys: &[String]) -> bool {
        if keys.is_empty() {
            return true;
        }
        let known = self.steps.get_or_init(|| {
            self.def
                .cases
                .iter()
                .flat_map(|c| &c.steps)
                .map(|s| s.key.as_str())
                .collect()
        });
        members(keys, known)
    }

    pub(super) fn valid_cases(&self, keys: &[String]) -> bool {
        if keys.is_empty() {
            return true;
        }
        let known = self
            .cases
            .get_or_init(|| self.def.cases.iter().map(|c| c.key.as_str()).collect());
        members(keys, known)
    }
}

fn members(keys: &[String], known: &HashSet<&str>) -> bool {
    let mut seen = HashSet::new();
    keys.iter()
        .all(|k| known.contains(k.as_str()) && seen.insert(k))
}

/// A new implementation of an existing clone retains its identity and
/// provenance. Changing roles or deriving from a new source needs a new key.
pub fn validate_lineage(previous: &Definition, next: &Definition) -> Result<(), String> {
    let originals: BTreeMap<_, _> = previous.programs.iter().map(|p| (&p.key, p)).collect();
    for p in &next.programs {
        if let Some(old) = originals.get(&p.key)
            && (old.kind != p.kind || old.parent != p.parent)
        {
            return Err(format!(
                "Clone '{}' under a new key to change its source or role",
                p.key
            ));
        }
    }
    Ok(())
}

/// Check all drafts and bindings before committing a Target revision.
/// Core roles and shipped defaults are never valid Target program keys.
pub fn validate_programs(def: &Definition) -> Result<(), String> {
    let release = catalog();
    let mut index = BTreeMap::new();
    for p in &def.programs {
        if !valid_key(&p.key) {
            return Err("Invalid Program key".into());
        }
        if release.roles.iter().any(|role| role.key == p.key) {
            return Err(format!("Program key '{}' belongs to AirStrike", p.key));
        }
        if index.insert(p.key.as_str(), p).is_some() {
            return Err(format!("Duplicate Program key '{}'", p.key));
        }
    }
    check_parents(&index)?;
    for kind in [
        ProgramKind::Collector,
        ProgramKind::Renderer,
        ProgramKind::Recovery,
    ] {
        active(def, kind)?;
    }
    let selectors = Selectors::new(def);
    for p in &def.programs {
        match p.kind {
            ProgramKind::Parser => {
                decode::<Parser>(p)?;
            }
            ProgramKind::Collector => decode::<Collector>(p)?.validate(&selectors)?,
            ProgramKind::Renderer => {
                decode::<Heading>(p)?.expand(&Run::default())?;
            }
            ProgramKind::Recovery => decode::<Recovery>(p)?.validate(&selectors)?,
        }
    }
    for case in &def.cases {
        for step in &case.steps {
            if matches!(step.parser.as_str(), "" | "result_parser") {
                continue;
            }
            if !index
                .get(step.parser.as_str())
                .is_some_and(|p| p.kind == ProgramKind::Parser && p.active)
            {
                return Err(format!(
                    "Case '{}' step '{}' needs an active parser",
                    case.key, step.key
                ));
            }
        }
    }
    Ok(())
}

// Follow each ancestry chain once, without recursion or relying on file order.
fn check_parents(index: &BTreeMap<&str, &Program>) -> Result<(), String> {
    let mut validated = HashSet::new();
    for mut child in index.values().copied() {
        let mut path = HashSet::new();
        while !validated.contains(child.key.as_str()) {
            if !path.insert(child.key.as_str()) {
                return Err(format!("Clone cycle at Program '{}'", child.key));
            }
            let role = match child.kind {
                ProgramKind::Collector => "result_collector",
                ProgramKind::Parser => "result_parser",
                ProgramKind::Renderer => "report_renderer",
                ProgramKind::Recovery => "recovery_procedure",
            };
            if child.parent == role
                || (child.parent.is_empty() && child.kind == ProgramKind::Recovery)
            {
                break;
            }
            child = index
                .get(child.parent.as_str())
                .filter(|p| p.kind == child.kind)
                .ok_or_else(|| format!("Program '{}' must derive from {role}", child.key))?;
        }
        validated.extend(path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Step, TestCase};

    fn parser(key: &str, parent: &str) -> Program {
        Program {
            key: key.into(),
            parent: parent.into(),
            active: true,
            kind: ProgramKind::Parser,
            content: "{}".into(),
            ..Default::default()
        }
    }

    #[test]
    fn drafts_can_reference_the_same_steps_without_accepting_duplicates_inside_a_policy() {
        let mut def = Definition {
            cases: vec![TestCase {
                steps: vec![Step {
                    key: "launch".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            programs: ["current", "draft"]
                .map(|key| Program {
                    key: key.into(),
                    kind: ProgramKind::Collector,
                    active: key == "current",
                    parent: "result_collector".into(),
                    content: r#"{"steps":["launch"]}"#.into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        validate_programs(&def).unwrap();
        for bad in [
            r#"{"steps":["launch","launch"]}"#,
            r#"{"steps":["unknown"]}"#,
        ] {
            def.programs[1].content = bad.into();
            assert!(validate_programs(&def).is_err());
        }
    }

    #[test]
    fn edits_retain_the_original_clone_identity() {
        let previous = Definition {
            programs: vec![parser("first", "result_parser"), parser("second", "first")],
            ..Default::default()
        };
        let mut next = previous.clone();
        next.programs[1].content = r#"{"format":"json"}"#.into();
        validate_lineage(&previous, &next).unwrap();
        next.programs[1].parent = "result_parser".into();
        validate_programs(&next).unwrap();
        assert!(validate_lineage(&previous, &next).is_err());
        next.programs[1].key = "third".into();
        validate_lineage(&previous, &next).unwrap();
    }

    #[test]
    fn only_same_role_target_clones_can_extend_a_default() {
        let mut def = Definition {
            programs: vec![parser("a", "b"), parser("b", "result_parser")],
            ..Default::default()
        };
        validate_programs(&def).unwrap();
        for bad in [
            parser("b", "a"),
            parser("b", "test_executor"),
            parser("b", "result_collector"),
            parser("b", "missing"),
            parser("b", ""),
            parser("a", "result_parser"),
        ] {
            def.programs[1] = bad;
            assert!(validate_programs(&def).is_err());
        }
        for key in ["test_executor", "result_parser", "judge", ".."] {
            def.programs = vec![parser(key, "result_parser")];
            assert!(validate_programs(&def).is_err());
        }
    }

    #[test]
    fn steps_choose_between_active_parsers_and_the_shipped_default() {
        let mut def = Definition {
            programs: vec![
                parser("one", "result_parser"),
                parser("two", "result_parser"),
            ],
            cases: vec![TestCase {
                steps: ["", "result_parser", "one", "two"]
                    .map(|name| Step {
                        parser: name.into(),
                        ..Default::default()
                    })
                    .into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        validate_programs(&def).unwrap();
        def.programs[0].active = false;
        assert!(validate_programs(&def).is_err());
        def.cases.clear();
        def.programs[0].content = r#"{"command":"hidden"}"#.into();
        assert!(validate_programs(&def).is_err());
    }
}
