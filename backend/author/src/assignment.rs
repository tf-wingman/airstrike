use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, MANUAL_COMPARISONS, Mode, ResolvedCase, Suite};
use airstrike_discovery::{credential_path, redact};
use airstrike_runner::Binding;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;

/// The same case and resolved variants used on the review sheet. Only the
/// checks listed in `automated` can receive a new native binding.
#[derive(Debug, Serialize)]
pub struct Assignment {
    pub case: Case,
    pub resolved: Vec<ResolvedCase>,
    pub references: BTreeMap<String, Value>,
    #[serde(skip)]
    pub(crate) design_digest: Option<String>,
    pub(crate) restore: BTreeMap<String, crate::prior::Restore>,
    pub automated: BTreeMap<String, Vec<String>>,
    pub gaps: Vec<String>,
    pub preserved: usize,
    pub manual: usize,
}

impl Assignment {
    /// The primary suite can define shared setup and limits beyond a single
    /// family. Other member IDs are unnecessary for an implementation turn.
    pub(crate) fn include_suite(&mut self, suite: Suite) -> Result<()> {
        suite.validate()?;
        ensure!(
            suite.id == self.case.suite_id && suite.case_ids.contains(&self.case.id),
            "Missing primary suite membership."
        );
        let data = serde_json::json!({
            "id":suite.id, "revision":suite.revision, "purpose":suite.purpose,
            "setup":suite.setup,"boundary":suite.boundary
        });
        let raw = data.to_string();
        ensure!(
            redact(&raw) == raw,
            "Use disposable references in shared setup."
        );
        self.references
            .insert(format!("suites/{}.json", suite.id), data);
        Ok(())
    }

    /// Keep partial drafts useful. A missing assertion, a manual observation,
    /// and an assertion already bound to this revision need different handling.
    pub fn prepare(
        case: Case,
        bindings: &[Binding],
        read: impl Fn(&str) -> Result<Value>,
    ) -> Result<Self> {
        Self::prepare_with_repairs(case, bindings, read, |_, _| false)
    }

    pub(crate) fn prepare_with_repairs(
        case: Case,
        bindings: &[Binding],
        read: impl Fn(&str) -> Result<Value>,
        needs_repair: impl Fn(&Case, &str) -> bool,
    ) -> Result<Self> {
        let raw = serde_json::to_string_pretty(&case)?;
        ensure!(
            redact(&raw) == raw,
            "Replace credential-like fields with disposable fixture references."
        );
        case.validate(Mode::Implement)?;
        let mut references = BTreeMap::new();
        for (folder, pins) in [
            ("fixtures", &case.fixtures),
            ("fixtures/rules", &case.rules),
        ] {
            for (id, version) in pins {
                let path = format!("{folder}/{id}.json");
                ensure!(
                    !credential_path(&path),
                    "A credential file cannot supply test data."
                );
                let data = read(&path).with_context(|| format!("Missing reference {path}"))?;
                ensure!(
                    data["id"] == *id && data["version"] == *version,
                    "Expected {path} at version {version}"
                );
                let raw = serde_json::to_string_pretty(&data)?;
                ensure!(
                    redact(&raw) == raw,
                    "A reference contains credential-like values."
                );
                references.insert(path, data);
            }
        }

        // Keep the pinned design intact for review. Resolve only supported
        // literals in the same copy that supplies the native assertions.
        let resolved = if case.rules.is_empty() {
            case.resolve_all()?
        } else {
            case.with_rule_values(|path| references.get(path).cloned().context("Missing rule"))?
                .resolve_all()?
        };
        let mut gaps = vec![];
        let mut automated = BTreeMap::new();
        let mut preserved = 0;
        let mut manual = 0;
        // The executor rejects the entire binding if any claimed ID is
        // unknown or manual, even when all automated checks are present.
        let native_ids: BTreeSet<_> = case
            .checks()
            .filter(|c| {
                case.implementation != "manual"
                    && c.manual_by.is_empty()
                    && !MANUAL_COMPARISONS.contains(&c.comparison.as_str())
            })
            .map(|c| &c.id)
            .collect();
        for row in &resolved {
            let id = &row.variant.id;
            let mut checks = vec![];
            for step in &row.steps {
                for check in &step.checks {
                    let at = format!("{} / {id} / {}", case.id, check.id);
                    if row.unresolved.contains(&check.id) {
                        gaps.push(format!(
                            "{at} needs an observation, comparison, expectation and evidence."
                        ));
                    } else if !check.manual_by.trim().is_empty() {
                        manual += 1;
                    } else if case.implementation == "manual" {
                        gaps.push(format!("{at} needs a human observer."));
                    } else {
                        checks.push(check.id.clone());
                    }
                }
            }
            let existing: Vec<_> = bindings
                .iter()
                .filter(|b| {
                    b.case_id == case.id && b.revision == case.revision && &b.variant_id == id
                })
                .collect();
            // A script on a disjoint target cannot stand in for a missing
            // script. Keep counting it while repairing only the missing one.
            let assign = existing.is_empty() || needs_repair(&case, id);
            // Each target runs one binding. A different profile's checks
            // cannot supply the observations missing from this one.
            for binding in existing {
                let bound: BTreeSet<_> = binding.check_ids.iter().collect();
                if !bound.is_subset(&native_ids) {
                    for c in bound.difference(&native_ids) {
                        gaps.push(format!(
                            "{} / {id} / {c} is unknown or manual. Review the binding in profile {}.",
                            case.id, binding.profile_id
                        ));
                    }
                } else if !checks.is_empty() {
                    preserved += 1;
                }
                for c in checks.iter().filter(|c| !bound.contains(*c)) {
                    gaps.push(format!(
                        "{} / {id} / {c} is absent from profile {}. Review the native test.",
                        case.id, binding.profile_id
                    ));
                }
            }
            if assign && !checks.is_empty() {
                automated.insert(id.clone(), checks);
            }
        }
        Ok(Self {
            case,
            resolved,
            references,
            design_digest: None,
            automated,
            restore: BTreeMap::new(),
            gaps,
            preserved,
            manual,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn sample() -> Case {
        serde_json::from_value(json!({
            "schema_version":1, "id":"save", "revision":3, "title":"Save", "suite_id":"docs",
            "actor":"editor", "operation":"save", "boundary":"API", "method":"example",
            "implementation":"service", "setup":"Disposable document", "cleanup":"Remove document",
            "variants":[{"id":"empty","inputs":{"title":null}}, {"id":"named","inputs":{"title":"New"}}],
            "steps":[{"id":"send","action":"Save the title","checks":[
                {"id":"title","observed":"saved title","comparison":"eq","expected":{"$input":"title"},"evidence":"reply"},
                {"id":"icon","observed":"icon","comparison":"judgment","expected":"visible","manual_by":"editor","evidence":"screen"},
                {"id":"state","observed":"later state","comparison":"eq","evidence":"second read"}
            ]}]
        })).unwrap()
    }

    #[test]
    fn send_the_shared_setup_without_unrelated_suite_members() {
        let mut job = Assignment::prepare(sample(), &[], |_| unreachable!()).unwrap();
        let suite: Suite = serde_json::from_value(json!({
            "schema_version":1,"revision":2,"id":"docs","title":"Docs",
            "purpose":"Title persistence","setup":"Private editor","boundary":"Service",
            "case_ids":["save","unrelated"]
        }))
        .unwrap();
        job.include_suite(suite).unwrap();
        let shared = &job.references["suites/docs.json"];
        assert_eq!(shared["setup"], "Private editor");
        assert_eq!(shared["revision"], 2);
        assert!(shared.get("case_ids").is_none());
    }

    #[test]
    fn assign_only_automated_resolved_checks() {
        let a = Assignment::prepare(sample(), &[], |_| unreachable!()).unwrap();
        assert_eq!(a.automated["named"], ["title"]);
        assert_eq!(a.automated["empty"], ["title"]);
        assert_eq!(a.manual, 2);
        assert_eq!(a.gaps.len(), 2);
        assert_eq!(a.resolved[0].steps[0].checks[0].expected, Some(Value::Null));
        assert_eq!(
            a.resolved[1].steps[0].checks[0].expected,
            Some(json!("New"))
        );
    }

    #[test]
    fn preserve_only_exact_case_revision_and_variant() {
        let mut old = Binding {
            profile_id: "api".into(),
            case_id: "save".into(),
            revision: 2,
            variant_id: "named".into(),
            native_id: "save_title".into(),
            check_ids: vec!["title".into()],
        };
        let a = Assignment::prepare(sample(), &[old.clone()], |_| unreachable!()).unwrap();
        assert_eq!(a.automated.len(), 2);
        old.revision = 3;
        let a = Assignment::prepare(sample(), &[old], |_| unreachable!()).unwrap();
        assert_eq!(a.automated.len(), 1);
        assert_eq!(a.preserved, 1);
        assert!(a.automated.contains_key("empty"));
    }

    #[test]
    fn report_missing_checks_per_profile_even_when_together_they_cover_the_variant() {
        let mut case = sample();
        case.steps[0].checks[2].expected = Some(json!("saved"));
        let binding = |profile: &str, check: &str| Binding {
            profile_id: profile.into(),
            case_id: "save".into(),
            revision: 3,
            variant_id: "named".into(),
            native_id: "save_title".into(),
            check_ids: vec![check.into()],
        };
        let bound = [binding("linux", "title"), binding("macos", "state")];
        let job = Assignment::prepare(case, &bound, |_| unreachable!()).unwrap();
        assert_eq!(job.preserved, 2);
        assert!(!job.automated.contains_key("named"));
        assert_eq!(job.automated["empty"], ["title", "state"]);
        assert_eq!(job.gaps.len(), 2);
        assert!(job.gaps[0].contains("save / named / state is absent from profile linux"));
        assert!(job.gaps[1].contains("save / named / title is absent from profile macos"));
    }

    #[test]
    fn hold_bindings_that_also_claim_a_manual_or_unknown_check() {
        let mut case = sample();
        case.steps[0].checks.truncate(2);
        let binding = |profile: &str, ids: &[&str]| Binding {
            profile_id: profile.into(),
            case_id: "save".into(),
            revision: 3,
            variant_id: "named".into(),
            native_id: "save_title".into(),
            check_ids: ids.iter().map(|id| (*id).into()).collect(),
        };
        let bound = [
            binding("linux", &["title", "icon"]),
            binding("macos", &["title", "removed"]),
            binding("windows", &["title"]),
        ];
        let job = Assignment::prepare(case.clone(), &bound, |_| unreachable!()).unwrap();
        assert_eq!(job.preserved, 1);
        assert_eq!(job.manual, 2);
        assert_eq!(job.gaps.len(), 2);
        assert!(job.gaps[0].contains("save / named / icon") && job.gaps[0].contains("linux"));
        assert!(job.gaps[1].contains("save / named / removed") && job.gaps[1].contains("macos"));

        // A bad binding still owns the variant. A second one would conflict.
        let job = Assignment::prepare(case.clone(), &bound[..1], |_| unreachable!()).unwrap();
        assert_eq!(job.preserved, 0);
        assert!(!job.automated.contains_key("named"));
        assert_eq!(job.automated["empty"], ["title"]);

        case.steps[0].checks[0].manual_by = "editor".into();
        let job = Assignment::prepare(case, &bound[2..], |_| unreachable!()).unwrap();
        assert_eq!(job.preserved, 0);
        assert!(job.automated.is_empty());
        assert_eq!(job.gaps.len(), 1);
        assert!(job.gaps[0].contains("save / named / title") && job.gaps[0].contains("windows"));
    }

    #[test]
    fn bind_pinned_literal_rules_and_keep_reference_shaped_inputs_unchanged() {
        let mut case = sample();
        case.rules.insert("visible".into(), "1".into());
        let reference = json!({"$rule":"visible"});
        case.steps[0].checks[1].expected = Some(reference.clone());
        case.variants[0]
            .expected
            .insert("state".into(), reference.clone());
        case.variants[1]
            .inputs
            .insert("title".into(), reference.clone());
        let invalid = Assignment::prepare(case.clone(), &[], |_| {
            Ok(json!({"id":"visible", "version":"1", "predicate":"custom"}))
        })
        .unwrap_err();
        assert!(invalid.to_string().contains("literal expected value"));
        let a = Assignment::prepare(case, &[], |_| {
            Ok(json!({"id":"visible", "version":"1", "expected":null}))
        })
        .unwrap();
        assert_eq!(a.case.variants[0].expected["state"], reference);
        assert_eq!(a.automated["empty"], ["title", "state"]);
        assert_eq!(a.automated["named"], ["title"]);
        assert_eq!(a.resolved[0].steps[0].checks[1].expected, Some(Value::Null));
        assert_eq!(a.resolved[0].steps[0].checks[2].expected, Some(Value::Null));
        assert_eq!(a.resolved[1].steps[0].checks[0].expected, Some(reference));
        assert_eq!(a.manual, 2);
    }

    #[test]
    fn withhold_credential_files_and_values_from_the_writer() {
        let mut case = sample();
        case.fixtures.insert("credentials".into(), "v1".into());
        assert!(Assignment::prepare(case, &[], |_| panic!("must not read")).is_err());
        let mut case = sample();
        case.fixtures.insert("doc".into(), "v1".into());
        assert!(
            Assignment::prepare(case, &[], |_| Ok(
                json!({"id":"doc","version":"v1","password":"example"})
            ))
            .is_err()
        );
        let mut case = sample();
        case.variants[0]
            .inputs
            .insert("token".into(), json!("example"));
        assert!(Assignment::prepare(case, &[], |_| unreachable!()).is_err());
    }

    #[test]
    fn never_substitute_the_latest_fixture_or_rule() {
        let mut case = sample();
        case.fixtures.insert("doc".into(), "v3".into());
        case.rules.insert("visible".into(), "v1".into());
        assert!(
            Assignment::prepare(case.clone(), &[], |_| Ok(
                json!({"id":"doc","version":"v4"})
            ))
            .is_err()
        );
        let a = Assignment::prepare(case, &[], |path| {
            Ok(match path {
                "fixtures/doc.json" => json!({"id":"doc","version":"v3","title":"New"}),
                "fixtures/rules/visible.json" => json!({"id":"visible","version":"v1"}),
                _ => unreachable!(),
            })
        })
        .unwrap();
        assert_eq!(a.references["fixtures/doc.json"]["title"], "New");
    }
}
