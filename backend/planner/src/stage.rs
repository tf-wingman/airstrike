use crate::{Obligation, Plan, SCOPE_PATH, proposal, select};
use airstrike_assessment::{
    ASSESSMENT_PATH, Assessment, EXISTING_PATH, Existing, ExistingSuite, INVENTORY_PATH, Operation,
};
use airstrike_discovery::{ExistingTest, Inventory, Surface};
use airstrike_harness::{Output, Stage};
use anyhow::{Result, ensure};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

const INSTRUCTIONS: &str = include_str!("scope.md");

fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() >= 3)
        .map(str::to_lowercase)
}

/// A lexical match suggests an assertion to inspect. It cannot satisfy an obligation.
fn upstream<'a>(ops: &[&Operation], tests: &'a [ExistingTest]) -> Vec<&'a ExistingTest> {
    let terms: BTreeSet<_> = ops
        .iter()
        .flat_map(|op| words(&op.title).chain(words(&op.resource)))
        .collect();
    let mut scored: Vec<_> = tests
        .iter()
        .filter_map(|test| {
            let score = words(&test.native_id)
                .chain(words(&test.path))
                .filter(|token| terms.contains(token))
                .collect::<BTreeSet<_>>()
                .len();
            (score > 0).then_some((Reverse(score), test))
        })
        .collect();
    scored.sort_by_key(|(score, test)| (*score, &test.id));
    scored
        .into_iter()
        .take(ops.len() * 3)
        .map(|(_, test)| test)
        .collect()
}

/// Keep inspector findings at suite level. Raw assertions belong only to the
/// specific offered test that contains them, never to its neighbors in a file.
fn suite_findings(existing: &Existing, offered: &[&ExistingTest]) -> Vec<ExistingSuite> {
    if existing.access != "source" || offered.is_empty() {
        return vec![];
    }
    let ids: BTreeSet<_> = offered.iter().map(|t| &t.id).collect();
    let paths: BTreeSet<_> = offered.iter().map(|t| &t.path).collect();
    let raw_checks: BTreeSet<_> = existing
        .tests
        .iter()
        .filter(|t| paths.contains(&t.path))
        .flat_map(|t| &t.checks)
        .collect();
    existing
        .suites
        .iter()
        .filter(|s| s.test_ids.iter().any(|id| ids.contains(id)))
        .cloned()
        .map(|mut suite| {
            suite.test_ids.retain(|id| ids.contains(id));
            suite.checks.retain(|check| !raw_checks.contains(check));
            suite
        })
        .collect()
}

fn unavailable_companions(existing: &Existing) -> usize {
    if existing.access != "source" {
        return 0;
    }
    existing
        .companions
        .iter()
        .filter(|c| c.access != "source")
        .map(|c| &c.reference)
        .collect::<BTreeSet<_>>()
        .len()
}

fn load(ctx: &Stage) -> Result<(Inventory, Assessment, Existing, Vec<Obligation>)> {
    let inventory: Inventory = ctx.json(INVENTORY_PATH)?;
    let assessment: Assessment = ctx.json(ASSESSMENT_PATH)?;
    ensure!(
        inventory.version == 1 && inventory.blind && assessment.schema_version == 1,
        "Expected a version 1 product assessment and independent inventory."
    );
    ensure!(
        assessment.source_revision == ctx.project.source_revision,
        "Assessment revision changed."
    );
    let existing: Existing = if ctx.project.inspect_tests {
        ctx.json(EXISTING_PATH)?
    } else {
        Existing::unavailable(&ctx.project.name, &ctx.project.source_revision, true)
    };
    ensure!(
        existing.schema_version == 1 && existing.source_revision == ctx.project.source_revision,
        "Existing test inventory revision changed."
    );
    let prior = if ctx.list("scope")?.iter().any(|name| name == SCOPE_PATH) {
        let old: Plan = ctx.json(SCOPE_PATH)?;
        ensure!(old.schema_version == 1, "Unknown prior scope format.");
        old.obligations
    } else {
        vec![]
    };
    Ok((inventory, assessment, existing, prior))
}

/// Omit presentation labels. A changed requirement, observation or assignment
/// invalidates the previous choice even if the operation ID is still present.
fn facts_key(ctx: &Stage, op: &Operation, assessment: &Assessment) -> String {
    let p = &ctx.project;
    let answers: Vec<_> = assessment
        .answers
        .iter()
        .filter(|a| a.subject == op.id || a.subject == op.area || a.subject == "product")
        .collect();
    let data = json!([
        p.source_revision,
        p.inputs,
        p.notes,
        p.include,
        p.exclude,
        p.inspect_tests,
        p.targets,
        ctx.instruction,
        op.id,
        op.actor,
        op.resource,
        op.preconditions,
        op.action,
        op.expected,
        op.prohibited,
        op.observation,
        op.basis,
        op.configurations,
        op.surface_ids,
        op.evidence,
        op.questions,
        answers,
        airstrike_methods::VERSION
    ]);
    crate::key(&[&data.to_string()])
}

fn identity_labels(row: &Obligation) -> Value {
    json!({
        "operation_id":row.operation_id, "actor":row.actor, "variant":row.variant,
        "initial_state":row.initial_state, "event":row.event, "observation":row.observation
    })
}

/// Offer a complete check only for matching facts. Other required checks in this
/// assignment supply identity labels for a fresh decision, without stale claims.
fn prior_context<'a>(
    prior: &'a [Obligation],
    facts: &BTreeMap<&String, String>,
    offered: &[&ExistingTest],
) -> (Vec<&'a Obligation>, Vec<Value>, Vec<Value>) {
    let mut reusable = vec![];
    let mut required_identities = vec![];
    let mut optional_questions = vec![];
    for row in prior {
        let Some(current) = facts.get(&row.operation_id) else {
            continue;
        };
        if current == &row.facts_key
            && row.decision == "include"
            && row.id == row.identity()
            && row.supported()
            && row.estimate_secs.unwrap_or_default() > 0
            && row
                .existing_tests
                .iter()
                .all(|test| offered.iter().any(|item| item.id == *test))
        {
            reusable.push(row);
        } else if row.required {
            required_identities.push(identity_labels(row));
        } else if current == &row.facts_key && row.decision == "include" {
            optional_questions.push(identity_labels(row));
        }
    }
    (reusable, required_identities, optional_questions)
}

/// Mention an earlier condition only when exactly one task now owns the old
/// primary surface. Never let another task inherit the decision or the result.
fn regrouped_hints(ops: &[&Operation], all: &[Operation], prior: &[Obligation]) -> Vec<Value> {
    let surfaces: BTreeSet<_> = ops.iter().flat_map(|op| &op.surface_ids).collect();
    prior
        .iter()
        .filter(|row| row.required && surfaces.contains(&row.operation_id))
        .filter_map(|row| {
            let mut owners = all
                .iter()
                .filter(|op| op.surface_ids.contains(&row.operation_id));
            let owner = owners.next()?;
            (owner.id != row.operation_id && owners.next().is_none()).then(|| {
                json!({
                    "current_operation": owner.id,
                    "previous_labels": identity_labels(row)
                })
            })
        })
        .collect()
}

/// Resolve the assessment's opaque IDs before asking which interface can
/// expose a failure. Only the assigned declarations establish provenance.
fn declarations(ops: &[&Operation], inventory: &Inventory) -> Value {
    fn receiver(item: &Surface) -> Option<(&str, &str)> {
        let owner = item
            .symbol
            .rsplit_once("::")
            .or_else(|| item.symbol.rsplit_once('.'))?
            .0;
        (item.kind == "method").then_some((item.path.as_str(), owner))
    }
    fn record(item: &Surface) -> Value {
        json!({
            "id":item.id, "kind":item.kind, "path":item.path, "line":item.line,
            "symbol":item.symbol, "declaration":item.evidence
        })
    }
    let ids: BTreeSet<_> = ops.iter().flat_map(|op| &op.surface_ids).collect();
    let mut linked = Vec::new();
    let mut owners = BTreeSet::new();
    let mut names = BTreeSet::new();
    for item in inventory.surfaces.iter().filter(|s| ids.contains(&s.id)) {
        linked.push(record(item));
        owners.extend(receiver(item));
        if item.kind == "type" {
            owners.insert((item.path.as_str(), item.symbol.as_str()));
        }
        names.extend(item.symbol.split([':', '.']));
        names.extend(
            item.evidence
                .split(|c: char| !c.is_alphanumeric() && c != '_'),
        );
    }
    // A receiver method or re-export can point to a usable interface.
    // Keep these hints separate. Similar names alone cannot prove a link.
    let related = inventory.surfaces.iter().filter(|item| {
        !ids.contains(&item.id)
            && (receiver(item).is_some_and(|r| owners.contains(&r))
                || (item.kind == "export"
                    && !item.name.is_empty()
                    && names.contains(item.name.as_str())))
    });
    let mut candidates = related.peekable();
    let hints = candidates.by_ref().take(16).map(record).collect::<Vec<_>>();
    json!({ "assigned":linked, "related":hints, "more_related":candidates.peek().is_some() })
}

async fn propose(
    ctx: &Stage,
    n: usize,
    ops: &[&Operation],
    assessment: &Assessment,
    existing: &Existing,
    prior: &[Obligation],
    inventory: &Inventory,
) -> Result<(Vec<Obligation>, Vec<String>)> {
    let answers: Vec<_> = assessment
        .answers
        .iter()
        .filter(|answer| {
            answer.subject == "product"
                || ops
                    .iter()
                    .any(|op| op.area == answer.subject || op.id == answer.subject)
        })
        .collect();
    let facts: BTreeMap<_, _> = ops
        .iter()
        .map(|op| (&op.id, facts_key(ctx, op, assessment)))
        .collect();
    let offered = if existing.access == "source" {
        upstream(ops, &existing.tests)
    } else {
        vec![]
    };
    let (reusable, required_identities, optional_questions) =
        prior_context(prior, &facts, &offered);
    let catalog = json!({
        "version":airstrike_methods::VERSION, "methods":*airstrike_methods::METHODS,
        "implementations":*airstrike_methods::IMPLEMENTATIONS,
        "existing_evidence": airstrike_methods::question("Q11")
    });
    let work = json!({
        "operations":ops, "answers":answers, "reusable":reusable,
        "declarations":declarations(ops, inventory),
        "required_identities":required_identities,
        "optional_questions":optional_questions,
        "regrouped_hints":regrouped_hints(ops, &assessment.operations, prior),
        "existing_access":existing.access, "upstream_candidates":offered,
        "upstream_suites":suite_findings(existing, &offered),
        "unavailable_companions":unavailable_companions(existing),
        "upstream_total":existing.tests.len()
    });
    let response = ctx
        .ask(
            &format!("scope-{n}"),
            INSTRUCTIONS,
            &catalog,
            &work,
            &proposal::schema(ops, &offered, &reusable),
        )
        .await?;
    let (mut rows, issues) = proposal::validate(
        response,
        ops,
        &offered,
        &[&ctx.project.notes, &ctx.instruction],
        &reusable,
    )?;
    for row in &mut rows {
        row.facts_key.clone_from(&facts[&row.operation_id]);
    }
    Ok((rows, issues))
}

/// An operation takes its ID from its primary surface. Another task can now
/// contain that surface without verifying the same requirement.
fn missing_decision(id: &str, operations: &[Operation]) -> String {
    if operations.iter().any(|op| op.id == id) {
        return "A required observation from the previous plan has no current decision.".into();
    }
    let owners = operations
        .iter()
        .filter(|op| op.surface_ids.iter().any(|surface| surface == id))
        .map(|op| format!("{} ({})", op.title, op.id))
        .collect::<Vec<_>>();
    if owners.is_empty() {
        return "The current assessment does not list the earlier operation or its primary surface.".into();
    }
    format!(
        "The earlier operation is absent. Compare its required observation with the current tasks that use its primary surface — {}.",
        owners.join(", ")
    )
}

/// A missing worker or operation cannot silently retire a previously required check.
fn retain_requirements(
    proposals: &mut Vec<Obligation>,
    previous: Vec<Obligation>,
    operations: &[Operation],
) {
    let prior: BTreeMap<_, _> = previous
        .into_iter()
        .filter(|r| r.required)
        .map(|r| (r.identity(), r))
        .collect();
    let mut seen = BTreeSet::new();
    for row in &mut *proposals {
        let id = row.identity();
        if prior.contains_key(&id) && row.decision != "exclude" {
            row.required = true;
        }
        seen.insert(id);
    }
    for (id, mut missing) in prior {
        if !seen.contains(&id) {
            missing.decision = "needs_decision".into();
            missing.reason = missing_decision(&missing.operation_id, operations);
            missing.activate_when = "Review the previous requirement against this revision.".into();
            missing.existing_tests.clear();
            proposals.push(missing);
        }
    }
}

/// Use the assigned Codex turns only for proposing scope. Selection runs once on all results.
pub async fn scope(ctx: &Stage) -> Result<Output> {
    let (inventory, assessment, existing, prior) = load(ctx)?;
    let mut ops: Vec<_> = assessment.operations.iter().collect();
    let required: BTreeSet<_> = prior
        .iter()
        .filter(|r| r.required)
        .map(|r| r.operation_id.as_str())
        .collect();
    ops.sort_by_key(|op| (!required.contains(op.id.as_str()), &op.area, &op.id));
    let mut gaps = vec![];
    if !assessment.gaps.is_empty() {
        gaps.push(format!(
            "{} unresolved assessment entries in {ASSESSMENT_PATH}.",
            assessment.gaps.len()
        ));
    }
    if existing.access == "source" && !existing.gaps.is_empty() {
        gaps.push(format!(
            "{} unresolved existing test entries in {EXISTING_PATH}.",
            existing.gaps.len()
        ));
    } else if existing.access != "source" {
        gaps.push(format!("Existing test evidence is {}.", existing.access));
    }
    let unavailable = unavailable_companions(&existing);
    if unavailable > 0 {
        let sources = if unavailable == 1 {
            "source"
        } else {
            "sources"
        };
        gaps.push(format!(
            "Companion checks and results are unknown for {unavailable} distinct external {sources} in {EXISTING_PATH}."
        ));
    }
    if ops.is_empty() {
        gaps.push("No assessed operation is available for scope.".into());
    }
    let mut proposals = vec![];
    let turns = ctx.remaining();
    let batch_size = ops.len().div_ceil(turns.max(1)).clamp(8, 16);
    let batches: Vec<_> = ops.chunks(batch_size).collect();
    let total = batches.len();
    ctx.progress(
        0,
        total,
        "Choose scope and methods from the assessed behavior.",
    );
    let mut complete = 0;
    let mut failed = 0;
    let mut last_error = String::new();
    {
        let mut workers = stream::iter(0..total.min(turns))
            .map(|n| {
                propose(
                    ctx,
                    n + 1,
                    batches[n],
                    &assessment,
                    &existing,
                    &prior,
                    &inventory,
                )
            })
            .buffer_unordered(ctx.project.parallel.max(1));
        while let Some(result) = workers.next().await {
            ensure!(!ctx.stopped(), "Scope stopped.");
            match result {
                Ok((rows, issues)) => {
                    proposals.extend(rows);
                    gaps.extend(issues);
                }
                Err(error) => {
                    failed += 1;
                    // Transport errors belong to the workflow, outside the product repository.
                    last_error = airstrike_discovery::redact(&error.to_string());
                }
            }
            complete += 1;
            ctx.progress(
                complete,
                total,
                format!("Processed {complete} of {total} scope assignments."),
            );
        }
    }
    ensure!(!ctx.stopped(), "Scope stopped.");
    if failed > 0 {
        ensure!(
            failed < complete,
            "All scope assignments failed. {last_error}"
        );
        gaps.push(format!(
            "{failed} scope assignments failed. See the workflow history."
        ));
    }
    if complete < total {
        gaps.push(format!(
            "Agent budget reached after {complete} of {total} scope assignments."
        ));
    }
    let covered: BTreeSet<_> = proposals.iter().map(|r| &r.operation_id).collect();
    for op in ops {
        if !covered.contains(&op.id) {
            gaps.push(format!("No valid scope decision for {}.", op.id));
        }
    }
    let covered: BTreeSet<_> = proposals.iter().flat_map(|r| &r.surface_ids).collect();
    for surface in &inventory.surfaces {
        if !covered.contains(&surface.id) {
            gaps.push(format!(
                "No scope decision for surface {} ({}).",
                surface.id, surface.name
            ));
        }
    }
    retain_requirements(&mut proposals, prior, &assessment.operations);
    let project = &ctx.project;
    let mut plan = select(
        &project.source_revision,
        &project.test_revision,
        project.max_cases,
        project.runner_secs,
        proposals,
        gaps,
    );
    plan.inputs_sha256 = crate::inputs_digest(&project.inputs);
    let mut out = Output::default();
    out.put_json(SCOPE_PATH, &plan)?;
    out.message = if plan.selected.is_empty() {
        let reason = plan
            .obligations
            .iter()
            .filter(|row| row.decision == "include")
            .max_by_key(|row| (row.required, row.consequence))
            .map(|row| row.selection_reason.as_str())
            .unwrap_or("No included scope decision. Review the assessment and scope gaps.");
        format!("No checks reached case design. {reason}")
    } else {
        format!(
            "Selected {} of {} obligations. Estimated runner time is {} s.",
            plan.selected.len(),
            plan.obligations.len(),
            plan.budget.estimated_secs
        )
    };
    out.gaps = plan.gaps;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn resolve_assigned_declarations_and_label_related_interfaces_as_hints() {
        let function = |id: &str, symbol: &str, path: &str| Surface {
            id: id.into(),
            symbol: symbol.into(),
            path: path.into(),
            kind: "method".into(),
            ..Surface::default()
        };
        let inventory = Inventory {
            surfaces: vec![
                Surface {
                    evidence: "pub fn can_edit(&self, actor: &User) -> bool".into(),
                    ..function("edit", "Document::can_edit", "doc.rs")
                },
                function("read", "Document::can_read", "doc.rs"),
                function("unrelated", "Document::delete", "other/doc.rs"),
                Surface {
                    kind: "export".into(),
                    name: "User".into(),
                    ..function("user", "auth::User", "lib.rs")
                },
            ],
            ..Inventory::default()
        };
        let op = Operation {
            surface_ids: vec!["edit".into()],
            ..Default::default()
        };
        let context = declarations(&[&op], &inventory);
        assert_eq!(context["assigned"].as_array().unwrap().len(), 1);
        assert_eq!(
            context["assigned"][0]["declaration"],
            inventory.surfaces[0].evidence
        );
        assert_eq!(context["related"][0]["id"], "read");
        assert_eq!(context["related"][1]["id"], "user");
        assert_eq!(context["more_related"], false);
        assert!(!context.to_string().contains("unrelated"));
        assert_eq!(declarations(&[], &inventory)["related"], json!([]));
    }

    fn fixture(turns: usize) -> Result<(TempDir, Stage)> {
        let root = tempfile::tempdir()?;
        let work = root.path().join("work");
        let agent = root.path().join("agent");
        for path in [&agent, &work.join("analysis"), &work.join("inventories")] {
            fs::create_dir_all(path)?;
        }
        let project = Project {
            name: "Synthetic notes".into(),
            source_revision: "source-1".into(),
            test_revision: "tests-1".into(),
            max_cases: 10,
            runner_secs: 600,
            parallel: 1,
            inputs: json!([{"kind":"documentation","location":"local","description":"The local notes API saves titles. Only owners can rename a note."}]),
            ..Default::default()
        };
        let mut allowed = Operation {
            id: "rename".into(),
            actor: "Owner".into(),
            resource: "Note".into(),
            area: "Editing".into(),
            title: "Rename a note".into(),
            preconditions: "Owner has note Draft".into(),
            action: "PATCH title to Final".into(),
            expected: "HTTP 200 and Final in a fresh read".into(),
            prohibited: "Changes to other notes".into(),
            observation: "GET in a new session".into(),
            risk: "Reported success without persistence".into(),
            basis: "contract".into(),
            evidence: vec!["input:1".into()],
            ..Default::default()
        };
        let mut refused = allowed.clone();
        refused.id = "refuse".into();
        refused.actor = "Viewer".into();
        refused.preconditions = "Viewer can read Draft".into();
        refused.expected = "HTTP 403 and Draft in a fresh read".into();
        refused.prohibited = "Any title change".into();
        refused.risk = "Refused request still changes title".into();
        allowed.questions = vec!["Q5".into()];
        let assessment = Assessment {
            schema_version: 1,
            source_revision: project.source_revision.clone(),
            operations: vec![allowed, refused],
            ..Default::default()
        };
        fs::write(work.join(ASSESSMENT_PATH), serde_json::to_vec(&assessment)?)?;
        fs::write(
            work.join(INVENTORY_PATH),
            serde_json::to_vec(&Inventory::default())?,
        )?;
        fs::write(work.join(EXISTING_PATH), "withheld by user")?;
        let stage = Stage::new(
            "scope",
            project,
            None,
            work,
            "Plan both API behaviors.".into(),
            Value::Null,
            Client::new(agent),
            turns,
            tokio::sync::mpsc::unbounded_channel().0,
        );
        Ok((root, stage))
    }

    #[tokio::test]
    async fn zero_turns_preserve_omissions_without_looking_at_hidden_tests() -> Result<()> {
        let (_root, mut stage) = fixture(0)?;
        let job = stage.clone();
        let result = tokio::spawn(async move { scope(&job).await }).await??;
        assert!(result.message.contains("No checks reached case design."));
        let plan: Plan = serde_json::from_str(&result.files[SCOPE_PATH])?;
        assert!(plan.selected.is_empty());
        assert!(plan.gaps.iter().any(|g| g.contains("rename")));
        assert!(plan.gaps.iter().any(|g| g.contains("refuse")));
        assert!(plan.gaps.iter().any(|g| g.contains("budget")));
        assert!(plan.gaps.iter().any(|g| g.contains("withheld")));
        assert_eq!(stage.spent(), 0);
        stage.project.source_revision = "different".into();
        assert!(scope(&stage).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn inspector_findings_follow_offered_ids_and_companions_stay_unknown() -> Result<()> {
        let (_root, mut stage) = fixture(0)?;
        stage.project.inspect_tests = true;
        let assessment: Assessment = stage.json(ASSESSMENT_PATH)?;
        let test = |name: &str, path: &str| ExistingTest {
            id: name.into(),
            native_id: format!("test_{name}"),
            path: path.into(),
            runner: "pytest".into(),
            checks: vec![format!("assert {name}()")],
            ..Default::default()
        };
        let companion = |line| airstrike_discovery::Companion {
            reference: "owner/external-tests".into(),
            owner: "owner".into(),
            access: "unknown".into(),
            path: "ci.yml".into(),
            line,
            evidence: "external tests".into(),
        };
        let index = Inventory {
            blind: false,
            tests: vec![
                test("rename", "api.py"),
                test("delete", "api.py"),
                test("publish", "post.py"),
            ],
            companions: vec![companion(1), companion(5)],
            ..Default::default()
        };
        let mut existing = Existing::from_inventory("notes", "source-1", index)?;
        let suite = &mut existing.suites[0];
        suite.owner = "Notes team".into();
        suite.implementation = "service".into();
        suite.fixtures.push("client".into());
        suite.checks.push("Checks response [api.py:7]".into());
        suite.limits.push("No fresh read.".into());
        let offered = upstream(&[&assessment.operations[0]], &existing.tests);
        let findings = suite_findings(&existing, &offered);
        assert_eq!(findings.len(), 1);
        let found = &findings[0];
        assert_eq!(found.test_ids, ["rename"]);
        assert_eq!(found.checks, ["Checks response [api.py:7]"]);
        assert_eq!(found.implementation, "service");
        assert_eq!(found.owner, "Notes team");
        assert_eq!(found.fixtures, ["client"]);
        assert!(found.limits.iter().any(|s| s == "No fresh read."));
        assert_eq!(offered[0].checks, ["assert rename()"]);

        fs::write(
            stage.tests.join(EXISTING_PATH),
            serde_json::to_vec(&existing)?,
        )?;
        let output = scope(&stage).await?;
        let plan: Plan = serde_json::from_str(&output.files[SCOPE_PATH])?;
        assert!(plan.selected.is_empty());
        assert!(
            plan.gaps
                .iter()
                .any(|g| g.contains("1 distinct external source"))
        );
        existing.access = "withheld".into();
        assert!(suite_findings(&existing, &offered).is_empty());
        assert_eq!(unavailable_companions(&existing), 0);
        Ok(())
    }

    fn prior_plan(stage: &Stage, assessment: &Assessment) -> Plan {
        let op = &assessment.operations[0];
        let primary = Obligation {
            operation_id: op.id.clone(),
            facts_key: facts_key(stage, op, assessment),
            suite: "Editing".into(),
            actor: op.actor.clone(),
            variant: "normal".into(),
            event: op.action.clone(),
            initial_state: op.preconditions.clone(),
            observation: "Fresh GET".into(),
            expected: "Final".into(),
            method: "example".into(),
            implementation: "service".into(),
            boundary: "Real API".into(),
            observations: vec!["saved".into()],
            decision: "include".into(),
            required: true,
            consequence: 4,
            estimate_secs: Some(10),
            ..Default::default()
        };
        let optional = Obligation {
            required: false,
            observation: "Unrelated title".into(),
            expected: "Preserved".into(),
            ..primary.clone()
        };
        select("source-1", "test-1", 1, 10, vec![primary, optional], vec![])
    }

    #[test]
    fn harmless_source_commit_requires_fresh_decisions_and_preserves_check_ids() -> Result<()> {
        let (_root, mut stage) = fixture(0)?;
        let mut assessment: Assessment = stage.json(ASSESSMENT_PATH)?;
        let old = prior_plan(&stage, &assessment);
        stage.project.source_revision = "source-2".into();
        assessment.source_revision = stage.project.source_revision.clone();
        let op = &assessment.operations[0];
        let facts = BTreeMap::from([(&op.id, facts_key(&stage, op, &assessment))]);
        let (reuse, identities, optional) = prior_context(&old.obligations, &facts, &[]);
        assert!(reuse.is_empty());
        assert!(optional.is_empty());
        assert_eq!(identities.len(), 1); // No optional checks or prior decisions.
        assert_eq!(identities[0].as_object().unwrap().len(), 6);
        let other = &assessment.operations[1];
        let unrelated = BTreeMap::from([(&other.id, facts_key(&stage, other, &assessment))]);
        assert!(
            prior_context(&old.obligations, &unrelated, &[])
                .1
                .is_empty()
        );

        let mut fresh = json!({
            "suite":"Editing", "risk":op.risk, "expected":op.expected, "prohibited":op.prohibited,
            "boundary":"Real API", "method":"example", "implementation":"service",
            "observations":["saved"], "purpose":"merge", "existing_tests":[],
            "decision":"include", "required":false, "consequence":4, "direct_impact":true,
            "estimate_secs":8, "reason":"Verify the saved title.", "activate_when":""
        });
        fresh
            .as_object_mut()
            .unwrap()
            .extend(identities[0].as_object().unwrap().clone());
        let reply = json!({"obligations":[fresh],"reuse":[]});
        let (mut rows, gaps) = proposal::validate(reply, &[op], &[], &[], &reuse)?;
        retain_requirements(&mut rows, old.obligations, &assessment.operations);
        let new = select("source-2", "test-2", 1, 10, rows, gaps);
        assert!(new.gaps.is_empty());
        assert_eq!(new.selected, old.required_obligations);
        assert_eq!(new.required_obligations, old.required_obligations);
        assert_eq!(new.obligations[0].expected, op.expected);
        assert_eq!(new.obligations[0].evidence, op.evidence);
        assert_eq!(new.budget.estimated_secs, 8);
        Ok(())
    }

    #[test]
    fn unchanged_replan_preserves_a_shared_family_but_rejects_stale_facts() -> Result<()> {
        let (_root, mut stage) = fixture(0)?;
        let assessment: Assessment = stage.json(ASSESSMENT_PATH)?;
        let mut op = assessment.operations[0].clone();
        let old = prior_plan(&stage, &assessment);
        op.title = "Edit a note's name".into();
        let candidates = |stage: &Stage, op: &Operation| {
            let facts = BTreeMap::from([(&op.id, facts_key(stage, op, &assessment))]);
            prior_context(&old.obligations, &facts, &[]).0
        };
        let offer = candidates(&stage, &op);
        assert_eq!(offer.len(), 2);
        let mut old_invalid = old.obligations.clone();
        old_invalid[0].observations = vec!["saved: check in a new session".into()];
        let facts = BTreeMap::from([(&op.id, facts_key(&stage, &op, &assessment))]);
        assert_eq!(prior_context(&old_invalid, &facts, &[]).0.len(), 1);
        let mut unpriced = old.obligations.clone();
        unpriced[0].estimate_secs = None;
        unpriced[1].estimate_secs = Some(0);
        let (reuse, required, optional) = prior_context(&unpriced, &facts, &[]);
        assert!(reuse.is_empty());
        assert_eq!(required.len(), 1);
        assert_eq!(optional.len(), 1);
        assert_ne!(required[0], optional[0]);
        let reply = json!({"obligations":[],"reuse":old.selected});
        let (rows, gaps) = proposal::validate(reply.clone(), &[&op], &[], &[], &offer)?;
        let new = select("source-1", "test-2", 1, 10, rows, gaps);
        assert_eq!(new.selected, old.selected);
        assert_eq!(new.obligations, old.obligations);
        assert_eq!(new.budget.estimated_secs, 10);
        assert!(new.gaps.is_empty());
        let mut changed = op.clone();
        changed.preconditions = "A different note is selected.".into();
        let stale = candidates(&stage, &changed);
        assert!(stale.is_empty());
        let (rows, gaps) = proposal::validate(reply, &[&changed], &[], &[], &stale)?;
        assert!(rows.is_empty() && !gaps.is_empty());
        stage.instruction.push_str(" Check installation.");
        assert!(candidates(&stage, &op).is_empty());
        Ok(())
    }

    #[test]
    fn preserve_previously_required_work_until_an_explicit_exclusion() {
        let a = Obligation {
            operation_id: "current".into(),
            decision: "include".into(),
            required: true,
            ..Default::default()
        };
        let b = Obligation {
            operation_id: "missing".into(),
            ..a.clone()
        };
        let c = Obligation {
            operation_id: "removed".into(),
            ..a.clone()
        };
        let mut input = vec![
            Obligation {
                required: false,
                ..a.clone()
            },
            Obligation {
                required: false,
                decision: "exclude".into(),
                ..c.clone()
            },
        ];
        retain_requirements(&mut input, vec![a, b, c], &[]);
        assert!(input[0].required);
        assert!(!input[1].required);
        assert!(input[2].required);
        assert_eq!(input[2].decision, "needs_decision");
        assert!(input[2].reason.contains("does not list"));
    }

    #[test]
    fn only_the_unique_new_owner_sees_the_earlier_labels() {
        let edit = Operation {
            id: "edit".into(),
            surface_ids: vec!["edit".into(), "save".into(), "format".into()],
            ..Default::default()
        };
        let copy = Operation {
            id: "copy".into(),
            surface_ids: vec!["copy".into(), "format".into()],
            ..Default::default()
        };
        let mut prior =
            ["edit", "save", "format", "copy", "removed", "save"].map(|id| Obligation {
                operation_id: id.into(),
                required: true,
                expected: "previous expectation".into(),
                ..Default::default()
            });
        prior.last_mut().unwrap().required = false;
        let ops = [edit, copy];
        let hints = regrouped_hints(&[&ops[0]], &ops, &prior);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0]["current_operation"], "edit");
        assert_eq!(hints[0]["previous_labels"], identity_labels(&prior[1]));
        assert!(!hints[0].to_string().contains("previous expectation"));
        assert!(regrouped_hints(&[&ops[1]], &ops, &prior).is_empty());
    }

    #[test]
    fn regrouped_requirements_name_exact_surface_matches_without_transferring_credit() {
        let op = |id: &str, title: &str, surface: &str| Operation {
            id: id.into(),
            title: title.into(),
            surface_ids: vec![id.into(), surface.into()],
            ..Default::default()
        };
        let current = [
            op("save", "Save document", "write"),
            op("publish", "Publish changes", "write"),
            op("copy", "Make a copy", "rewrite"),
        ];
        let old = Obligation {
            operation_id: "write".into(),
            existing_tests: vec!["old-test".into()],
            required: true,
            selected: true,
            decision: "include".into(),
            ..Default::default()
        };
        let original = old.identity();
        let mut rows = vec![];
        retain_requirements(&mut rows, vec![old], &current);
        let plan = select("new", "test", 1, 10, rows, vec![]);
        assert_eq!(plan.required_obligations, [original]);
        assert!(plan.selected.is_empty());
        let gap = &plan.obligations[0];
        assert!(!gap.selected && gap.existing_tests.is_empty());
        assert_eq!(gap.decision, "needs_decision");
        assert!(gap.reason.contains("Save document (save)"));
        assert!(gap.reason.contains("Publish changes (publish)"));
        assert!(!gap.reason.contains("copy"));
        assert!(missing_decision("save", &current).contains("no current decision"));
    }

    #[tokio::test]
    #[ignore = "one real local Codex assignment on synthetic evidence"]
    async fn live_scope_preserves_both_mutation_and_refusal() -> Result<()> {
        let (_root, stage) = fixture(1)?;
        let result = scope(&stage).await?;
        let plan: Plan = serde_json::from_str(&result.files[SCOPE_PATH])?;
        for op in ["rename", "refuse"] {
            assert!(
                plan.obligations
                    .iter()
                    .any(|r| r.operation_id == op && r.selected),
                "{op} omitted: {:?}",
                plan.gaps
            );
        }
        assert_eq!(stage.spent(), 1);
        eprintln!("{}", result.message);
        for row in &plan.obligations {
            eprintln!(
                "{} / {} / {} / {}",
                row.operation_id, row.method, row.implementation, row.observation
            );
        }
        Ok(())
    }
}
