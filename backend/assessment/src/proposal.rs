//! Translate an agent's local labels into product IDs. Only evidence visible
//! in this assignment can support a behavior or an answer.
use crate::{Answer, Assessment, Operation, evidence::Extract};
use airstrike_discovery::Surface;
use airstrike_methods::{QUESTIONS, question};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn object(fields: Value) -> Value {
    let required = fields.as_object().unwrap().keys().collect::<Vec<_>>();
    json!({"type":"object","additionalProperties":false,"properties":fields,"required":required})
}

/// All fields are explicit, including empty lists and unresolved choices.
pub fn schema() -> Value {
    let text = json!({"type":"string"});
    let list = json!({"type":"array","items":text});
    let ids = QUESTIONS
        .iter()
        .filter(|q| q.id != "Q11")
        .map(|q| &q.id)
        .collect::<Vec<_>>();
    let operation = object(json!({
        "id":text,"title":text,"area":text,"actor":text,"resource":text,
        "preconditions":text,"action":text,"expected":text,"prohibited":text,
        "observation":text,"risk":text,
        "basis":{"type":"string","enum":["contract","current behavior","user decision","conflicting","unknown"]},
        "configurations":list,"surface_ids":list,"evidence":list,
        "questions":{"type":"array","items":{"type":"string","enum":ids}}
    }));
    let answer = object(json!({
        "question_id":{"type":"string","enum":ids},"subject":text,"answer":text,
        "status":{"type":"string","enum":["supported","unknown","conflicting","inapplicable"]},
        "evidence":list,"unresolved":text
    }));
    object(json!({
        "summary":text,"operations":{"type":"array","items":operation},
        "answers":{"type":"array","items":answer},"gaps":list,"requested_reads":list
    }))
}

/// A model cannot supply a source revision, a stored ID or an extra scanner row.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub summary: String,
    pub operations: Vec<Operation>,
    pub answers: Vec<Answer>,
    pub gaps: Vec<String>,
    pub requested_reads: Vec<String>,
}

/// Local names have meaning only within the assignment which produced them.
#[derive(Default)]
pub struct References<'a> {
    pub sources: &'a [Extract],
    pub surfaces: Vec<&'a Surface>,
    pub inputs: usize,
    pub notes: bool,
    pub targets: bool,
    pub contracts: BTreeSet<&'a str>,
}

impl References<'_> {
    pub(crate) fn resolves(&self, reference: &str) -> bool {
        let Some((path, n)) = reference.rsplit_once(':') else {
            return false;
        };
        let Ok(line) = n.parse::<usize>() else {
            return false;
        };
        match path {
            "input" => (1..=self.inputs).contains(&line),
            "notes" => line == 1 && self.notes,
            "targets" => line == 1 && self.targets,
            _ => {
                self.sources
                    .iter()
                    .any(|s| s.path == path && s.lines.contains_key(&line))
                    || self
                        .surfaces
                        .iter()
                        .any(|s| s.path == path && s.line == line)
            }
        }
    }

    fn surface(&self, id: &str) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.id == id).copied()
    }

    /// An unindexed task uses its assigned entry point and the evidence path.
    /// A change of line number or expectation preserves that identity.
    fn extra(&self, operation: &Operation) -> Surface {
        let (path, line) = operation.evidence[0].rsplit_once(':').unwrap();
        let symbol = operation.id.trim();
        let digest = Sha256::digest(format!("{path}\0{symbol}").as_bytes());
        Surface {
            id: format!("op_{digest:x}")[..27].into(),
            kind: if path == "input" || path == "notes" {
                "declared"
            } else {
                "identified"
            }
            .into(),
            name: operation.title.clone(),
            symbol: symbol.into(),
            path: path.into(),
            line: line.parse().unwrap(),
            evidence: operation.evidence[0].clone(),
            ..Surface::default()
        }
    }
}

impl Proposal {
    /// Preserve valid siblings when one record fails. Check unanswered
    /// questions after combining the evidence from all work groups.
    pub fn ground(self, refs: &References) -> (Assessment, Vec<Surface>) {
        let mut result = Assessment {
            schema_version: 1,
            summary: self.summary,
            gaps: self.gaps,
            ..Default::default()
        };
        let mut candidates = BTreeMap::new();
        let mut claims = BTreeMap::<String, usize>::new();
        for mut op in self.operations {
            let local = op.id.trim().to_string();
            if local.is_empty()
                || local == "product"
                || candidates.contains_key(&local)
                || [&op.title, &op.actor, &op.action, &op.area, &op.observation]
                    .iter()
                    .any(|s| s.trim().is_empty())
            {
                result.gaps.push(format!(
                    "Missing operation details or repeated local ID for {}.",
                    op.title
                ));
                continue;
            }
            let cited = op.evidence.len();
            op.evidence
                .retain(|s| refs.resolves(s) && !s.starts_with("targets:"));
            if cited != op.evidence.len() {
                result
                    .gaps
                    .push(format!("{} cited unavailable evidence.", op.title));
            }
            if op.evidence.is_empty() {
                result
                    .gaps
                    .push(format!("No task evidence for {}.", op.title));
                continue;
            }
            let mut seen = BTreeSet::new();
            op.surface_ids.retain(|id| {
                if refs.surface(id).is_none() {
                    result
                        .gaps
                        .push(format!("{} referenced an unassigned surface.", op.title));
                    false
                } else {
                    seen.insert(id.clone())
                }
            });
            if op.surface_ids.is_empty() {
                // Recover a mistyped scanner ID only from an exact location.
                for reference in &op.evidence {
                    let mut matches = refs
                        .surfaces
                        .iter()
                        .filter(|s| format!("{}:{}", s.path, s.line) == *reference);
                    if let (Some(entry), None) = (matches.next(), matches.next()) {
                        op.surface_ids.push(entry.id.clone());
                        break;
                    }
                }
            }
            if let Some(id) = op.surface_ids.first() {
                *claims.entry(id.clone()).or_default() += 1;
            }
            candidates.insert(local, op);
        }
        let mut aliases = BTreeMap::new();
        let mut extra = Vec::new();
        let mut subjects = BTreeSet::from(["product".to_string()]);
        for (local, mut op) in candidates {
            // A branch can cite its parent as its only scanned surface.
            // Preserve the parent's ID for the exact symbol. Other branches
            // get independent IDs, regardless of which was listed first.
            if op.surface_ids.first().is_none_or(|id| {
                claims[id] > 1 && !refs.surface(id).is_some_and(|s| s.symbol == local)
            }) {
                let surface = refs.extra(&op);
                op.surface_ids.insert(0, surface.id.clone());
                extra.push(surface);
            }
            op.id = op.surface_ids[0].clone();
            if !subjects.insert(op.id.clone()) {
                result
                    .gaps
                    .push(format!("Repeated owner for surface {}.", op.id));
                continue;
            }
            if matches!(op.basis.as_str(), "contract" | "user decision")
                && !op.evidence.iter().any(|e| {
                    e.rsplit_once(':').is_some_and(|(path, _)| {
                        matches!(path, "notes" | "input")
                            || (op.basis == "contract" && refs.contracts.contains(path))
                    })
                })
            {
                op.basis = "current behavior".into();
            }
            if op.expected.trim().is_empty() {
                op.basis = "unknown".into();
            }
            subjects.insert(op.area.clone());
            aliases.insert(local, op.id.clone());
            op.questions
                .retain(|id| id.starts_with('Q') && id != "Q11" && question(id).is_some());
            op.questions.push("Q1".into());
            result.operations.push(op);
        }
        let mut answered = BTreeSet::new();
        for mut row in self.answers {
            // Only the backend can group validated citations from separate workers.
            row.citation_groups.clear();
            if let Some(id) = aliases.get(&row.subject) {
                row.subject = id.clone();
            }
            if question(&row.question_id).is_none()
                || row.question_id == "Q11"
                || !subjects.contains(&row.subject)
                || (row.answer.trim().is_empty()
                    && (row.status != "unknown" || row.unresolved.trim().is_empty()))
            {
                result.gaps.push(format!(
                    "Unresolved subject or answer for {}.",
                    row.question_id
                ));
                continue;
            }
            row.evidence.retain(|e| refs.resolves(e));
            if matches!(row.status.as_str(), "supported" | "conflicting") && row.evidence.is_empty()
            {
                result.gaps.push(format!(
                    "Missing evidence for {} on {}.",
                    row.question_id, row.subject
                ));
                continue;
            }
            if !answered.insert((row.subject.clone(), row.question_id.clone())) {
                result.gaps.push(format!(
                    "Repeated answer for {} on {}.",
                    row.question_id, row.subject
                ));
                continue;
            }
            if row.question_id.starts_with('Q') && row.status != "inapplicable" {
                for op in &mut result.operations {
                    if op.id == row.subject || op.area == row.subject {
                        op.questions.push(row.question_id.clone());
                    }
                }
            }
            result.answers.push(row);
        }
        for op in &mut result.operations {
            op.questions.sort();
            op.questions.dedup();
            if [&op.id, &op.area]
                .into_iter()
                .any(|subject| answered.contains(&(subject.clone(), "Q1".into())))
            {
                continue;
            }
            let status = match op.basis.as_str() {
                "unknown" | "conflicting" => op.basis.clone(),
                _ => "supported".into(),
            };
            result.answers.push(Answer {
                subject: op.id.clone(),
                question_id: "Q1".into(),
                status,
                evidence: op.evidence.clone(),
                citation_groups: Vec::new(),
                answer: format!(
                    "{}. {} {} {} Expected {} Prohibited {} Observe {}",
                    op.actor,
                    op.preconditions,
                    op.action,
                    op.configurations.join(", "),
                    op.expected,
                    op.prohibited,
                    op.observation
                ),
                unresolved: if op.expected.trim().is_empty() {
                    "What result must this operation produce?".into()
                } else {
                    String::new()
                },
            });
        }
        (result, extra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> Operation {
        Operation {
            id: "add".into(),
            title: "Add a note".into(),
            area: "Editing".into(),
            actor: "Author".into(),
            resource: "note".into(),
            action: "Submit text.".into(),
            expected: "Saved.".into(),
            prohibited: "No duplicates.".into(),
            observation: "Reload the note.".into(),
            basis: "contract".into(),
            evidence: vec!["app.rs:3".into()],
            questions: vec!["Q2".into(), "Q6".into()],
            ..Operation::default()
        }
    }

    #[test]
    fn rejects_unseen_references_and_restores_scanner_identity() {
        let surface = Surface {
            id: "op_actual".into(),
            path: "app.rs".into(),
            line: 3,
            ..Default::default()
        };
        let refs = References {
            surfaces: vec![&surface],
            ..Default::default()
        };
        let mut op = task();
        op.surface_ids = vec!["op_other".into(), "op_actual".into()];
        let made_up = Operation {
            id: "remove".into(),
            evidence: vec!["app.rs:1".into()],
            ..task()
        };
        let answer = Answer {
            subject: "add".into(),
            question_id: "Q2".into(),
            answer: "Blank input is rejected.".into(),
            status: "supported".into(),
            evidence: vec!["app.rs:3".into()],
            ..Default::default()
        };
        let reply = Proposal {
            operations: vec![op, made_up],
            answers: vec![answer],
            ..Default::default()
        };
        let (result, extra) = reply.ground(&refs);
        assert!(extra.is_empty());
        assert_eq!(result.operations.len(), 1);
        assert_eq!(result.operations[0].basis, "current behavior");
        assert_eq!(result.operations[0].surface_ids, ["op_actual"]);
        assert_eq!(result.answers[0].subject, "op_actual");
        assert!(result.answers.iter().any(|a| a.question_id == "Q1"));
        assert!(result.operations[0].questions.contains(&"Q6".into()));
    }

    #[test]
    fn citing_a_parent_type_from_another_task_does_not_rename_its_constructor() {
        let parent = Surface {
            id: "type_id".into(),
            symbol: "Document".into(),
            path: "app.rs".into(),
            line: 3,
            ..Default::default()
        };
        let refs = References {
            surfaces: vec![&parent],
            ..Default::default()
        };
        let constructor = Operation {
            id: "Document".into(),
            ..task()
        };
        let method = Operation {
            id: "Document.format".into(),
            ..task()
        };
        for operations in [
            vec![constructor.clone()],
            vec![method.clone(), constructor.clone()],
            vec![constructor, method],
        ] {
            let expected_branches = operations.len() - 1;
            let (result, extra) = Proposal {
                operations,
                ..Default::default()
            }
            .ground(&refs);
            assert_eq!(extra.len(), expected_branches);
            assert!(result.operations.iter().any(|op| op.id == "type_id"));
            assert!(extra.iter().all(|s| s.symbol == "Document.format"));
        }
    }

    #[test]
    fn shared_dispatchers_keep_branch_identity_when_claim_order_changes() {
        let menu = Surface {
            id: "menu".into(),
            path: "app.rs".into(),
            line: 3,
            ..Default::default()
        };
        let help = Surface {
            id: "help".into(),
            line: 7,
            ..menu.clone()
        };
        let refs = References {
            surfaces: vec![&menu, &help],
            ..Default::default()
        };
        // The first task recovers the menu from its citation. The second
        // names the same menu directly. Help has its own entry point.
        let mut operations = vec![
            task(),
            Operation {
                id: "remove".into(),
                title: "Remove a note".into(),
                surface_ids: vec!["menu".into(), "menu".into()],
                ..task()
            },
            Operation {
                id: "get_help".into(),
                title: "Show help".into(),
                evidence: vec!["app.rs:7".into()],
                ..task()
            },
        ];
        let ground = |operations| {
            Proposal {
                operations,
                ..Default::default()
            }
            .ground(&refs)
        };
        let (first, branches) = ground(operations.clone());
        operations.reverse();
        let (second, _) = ground(operations);
        assert_eq!(json!(first.operations), json!(second.operations));
        assert_eq!(first.operations.len(), 3);
        assert_eq!(branches.len(), 2);
        assert_ne!(branches[0].id, branches[1].id);
        for branch in branches {
            let op = first
                .operations
                .iter()
                .find(|op| op.id == branch.id)
                .unwrap();
            assert_eq!(op.surface_ids, [branch.id.as_str(), "menu"]);
        }
        assert!(first.operations.iter().any(|op| op.id == "help"));
    }

    #[test]
    fn preserve_open_questions_without_claiming_an_unstated_result() {
        let refs = References {
            inputs: 1,
            ..Default::default()
        };
        let reply = Proposal {
            operations: vec![Operation {
                expected: String::new(),
                evidence: vec!["input:1".into()],
                ..task()
            }],
            answers: vec![Answer {
                subject: "add".into(),
                question_id: "Q2".into(),
                status: "unknown".into(),
                unresolved: "Is empty input valid?".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let (result, _) = reply.ground(&refs);
        assert_eq!(result.operations[0].basis, "unknown");
        assert_eq!(result.answers.len(), 2);
        assert!(
            result
                .answers
                .iter()
                .all(|answer| answer.status == "unknown" && !answer.unresolved.is_empty())
        );
        assert!(result.operations[0].questions.contains(&"Q6".into()));
    }

    #[test]
    fn two_input_classes_alone_do_not_establish_an_option_interaction() {
        let refs = References {
            inputs: 1,
            ..Default::default()
        };
        let candidate = Operation {
            evidence: vec!["input:1".into()],
            configurations: vec!["Empty text".into(), "Nonempty text".into()],
            ..task()
        };
        let reply = Proposal {
            operations: vec![candidate.clone()],
            ..Default::default()
        };
        let (result, _) = reply.ground(&refs);
        assert!(!result.operations[0].questions.contains(&"Q9".into()));

        let mut interactive = candidate;
        interactive.questions.push("Q9".into());
        let reply = Proposal {
            operations: vec![interactive],
            ..Default::default()
        };
        let (result, _) = reply.ground(&refs);
        assert!(result.operations[0].questions.contains(&"Q9".into()));
    }

    #[test]
    fn a_deployment_description_supplies_evidence_without_a_source_checkout() {
        let refs = References {
            inputs: 1,
            targets: true,
            ..Default::default()
        };
        let mut op = task();
        op.evidence = vec!["input:1".into()];
        let mut unrelated = task();
        unrelated.id = "second".into();
        unrelated.evidence = vec!["targets:1".into()];
        let reply = Proposal {
            operations: vec![op, unrelated],
            ..Default::default()
        };
        let (result, extra) = reply.ground(&refs);
        assert_eq!(result.operations.len(), 1);
        assert_eq!(extra[0].kind, "declared");
        assert_eq!(extra[0].symbol, "add");
        assert_eq!(extra[0].id, result.operations[0].id);
    }
}
