use super::{
    ASSESSMENT_PATH, Answer, Assessment, INVENTORY_PATH, Operation,
    evidence::{Batch, Extract, extract, product_batches},
    links::{READ_LIMIT, related, requested},
    proposal::{Proposal, References, schema},
};
use airstrike_discovery::{Inventory, Options, Surface, scan};
use airstrike_harness::{Output, Stage};
use airstrike_methods::QUESTIONS;
use anyhow::{Result, ensure};
use futures_util::{StreamExt, stream};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Each pass constructs its own index directly from the authorized snapshot.
/// A Git asset from an earlier stage can never expand the read boundary.
pub(crate) async fn discover(ctx: &Stage, blind: bool) -> Result<Inventory> {
    ensure!(!ctx.stopped(), "Assessment stopped");
    ensure!(blind || ctx.project.inspect_tests, "Test access withheld");
    let Some(root) = ctx.source.clone() else {
        return Ok(Inventory::default());
    };
    let options = Options {
        blind,
        include: ctx.project.include.clone(),
        exclude: ctx.project.exclude.clone(),
        ..Options::default()
    };
    tokio::task::spawn_blocking(move || scan(&root, &options)).await?
}

/// Include a small amount of shared documentation or runner setup. Sort by
/// path depth first to favor the product's own overview over nested examples.
pub(crate) async fn sources(
    ctx: &Stage,
    index: Arc<Inventory>,
    batch: Batch,
) -> Result<Vec<Extract>> {
    let Some(root) = ctx.source.clone() else {
        return Ok(vec![]);
    };
    tokio::task::spawn_blocking(move || {
        let mut files = batch.extract(&root, &index)?;
        let mut context = index
            .files
            .iter()
            .filter(|f| {
                if index.blind {
                    f.kind == "manifest"
                        || (f.kind == "documentation"
                            && f.path
                                .rsplit('/')
                                .next()
                                .is_some_and(|s| s.to_ascii_lowercase().starts_with("readme")))
                } else {
                    f.kind == "ci" || f.kind == "manifest"
                }
            })
            .filter(|f| !batch.paths.contains(&f.path))
            .collect::<Vec<_>>();
        context.sort_by_key(|f| (f.path.matches('/').count(), f.kind == "manifest", &f.path));
        for file in context.into_iter().take(4) {
            files.push(extract(&root, &index, &file.path, &[], 4096)?);
        }
        Ok(files)
    })
    .await?
}

async fn review(
    ctx: &Stage,
    index: Arc<Inventory>,
    ordinal: usize,
    batch: Batch,
    can_follow_up: bool,
) -> Result<(Assessment, Vec<Surface>)> {
    ensure!(!ctx.stopped(), "Assessment stopped");
    let mut excerpts = sources(ctx, index.clone(), batch.clone()).await?;
    let surfaces: Vec<_> = batch.entries.iter().map(|&i| &index.surfaces[i]).collect();
    let questions = QUESTIONS
        .iter()
        .filter(|q| q.id != "Q11")
        .collect::<Vec<_>>();
    let methods = json!({"questions":questions});
    let available = if can_follow_up {
        related(&index, &excerpts)
    } else {
        BTreeMap::new()
    };
    let mut work = json!({
        "product_overview":ordinal==0,"assigned_files":batch.paths,
        "surfaces":surfaces,"excerpts":excerpts,"related_symbols":available,
        "read_allowance":available.len().min(READ_LIMIT),
    });
    let item = format!("Product area {}", ordinal + 1);
    let instructions = include_str!("understand.md");
    let schema = schema();
    let reply = ctx
        .ask(&item, instructions, &methods, &work, &schema)
        .await?;
    let mut proposal: Proposal = serde_json::from_value(reply)?;
    if !proposal.requested_reads.is_empty() {
        let requests = std::mem::take(&mut proposal.requested_reads);
        let extra = if let Some(root) = ctx.source.clone()
            && !available.is_empty()
        {
            let scan = index.clone();
            tokio::task::spawn_blocking(move || requested(&root, &scan, &available, &requests))
                .await?
        } else {
            vec![]
        };
        if !extra.is_empty() {
            work["additional_excerpts"] = json!(extra);
            work["prior_draft"] = json!(proposal);
            work["read_allowance"] = json!(0);
            let follow_up = ctx
                .ask(
                    &format!("{item} definitions"),
                    instructions,
                    &methods,
                    &work,
                    &schema,
                )
                .await;
            ensure!(!ctx.stopped(), "Assessment stopped");
            match follow_up.and_then(|v| Ok(serde_json::from_value::<Proposal>(v)?)) {
                Ok(updated) => {
                    excerpts.extend(extra);
                    proposal = updated;
                }
                Err(_) => proposal.gaps.push(format!(
                    "{item} could not review the additional definitions."
                )),
            }
        } else {
            proposal.gaps.push(format!(
                "{item} requested definitions outside its available evidence."
            ));
        }
    }
    let refs = References {
        inputs: ctx.project.inputs.as_array().map_or(0, Vec::len),
        notes: !ctx.project.notes.trim().is_empty(),
        targets: ctx
            .project
            .targets
            .as_array()
            .is_some_and(|v| !v.is_empty()),
        sources: &excerpts,
        surfaces,
        contracts: index
            .files
            .iter()
            .filter(|f| f.kind == "documentation" || f.language == "schema")
            .map(|f| f.path.as_str())
            .collect(),
    };
    Ok(proposal.ground(&refs))
}

fn extend_unique(values: &mut Vec<String>, additional: Vec<String>) {
    for value in additional {
        if !values.contains(&value) {
            values.push(value);
        }
    }
}

/// The review sheet links to a question by subject and catalog ID. Keep all
/// evidence at that single address when several workers examine the same area.
fn merge_answer(current: &mut Answer, additional: Answer) {
    for (text, extra) in [
        (&mut current.answer, additional.answer),
        (&mut current.unresolved, additional.unresolved),
    ] {
        if !extra.is_empty() && !text.lines().any(|line| line == extra) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&extra);
        }
    }
    if current.evidence != additional.evidence
        && !current.evidence.is_empty()
        && !additional.evidence.is_empty()
    {
        if current.citation_groups.is_empty() {
            current.citation_groups.push(current.evidence.clone());
        }
        if !current.citation_groups.contains(&additional.evidence) {
            current.citation_groups.push(additional.evidence.clone());
        }
    }
    extend_unique(&mut current.evidence, additional.evidence);
    if current.status != additional.status {
        current.status = match (current.status.as_str(), additional.status.as_str()) {
            ("conflicting", _) | (_, "conflicting") => "conflicting",
            ("unknown", _) | (_, "unknown") => "unknown",
            _ => "conflicting",
        }
        .into();
    }
}

/// A task keeps one display area. Scope still needs the evidence from every
/// other area that examined it, without assigning that evidence to its peers.
fn link_answers(
    supplied: Vec<Answer>,
    displaced: &BTreeMap<String, BTreeSet<String>>,
    operations: &[Operation],
) -> BTreeMap<(String, String), Answer> {
    let areas: BTreeSet<_> = operations.iter().map(|op| &op.area).collect();
    let mut linked = BTreeMap::new();
    let mut keep = |row: Answer| {
        let key = (row.subject.clone(), row.question_id.clone());
        if let Some(first) = linked.get_mut(&key) {
            merge_answer(first, row);
        } else {
            linked.insert(key, row);
        }
    };
    for row in supplied {
        if let Some(ids) = displaced.get(&row.subject) {
            for id in ids {
                let mut shared = row.clone();
                shared.subject.clone_from(id);
                for text in [&mut shared.answer, &mut shared.unresolved] {
                    if !text.is_empty() {
                        *text = format!("{} — {text}", row.subject);
                    }
                }
                keep(shared);
            }
            if !areas.contains(&row.subject) {
                continue;
            }
        }
        keep(row);
    }
    linked
}

/// Several workers can trace the same entry point through different branches.
/// Compare effects only at the same observation, including later pairs of
/// workers. Leave semantic differences between descriptions to scope review.
fn conflicting_effects(views: &[Operation]) -> bool {
    let mut effects = BTreeMap::new();
    views.iter().any(|op| {
        let choices: BTreeSet<_> = op.configurations.iter().collect();
        let at = (
            &op.actor,
            &op.resource,
            &op.preconditions,
            &op.action,
            choices,
            &op.observation,
        );
        let effect = (&op.expected, &op.prohibited);
        op.basis == "conflicting" || effects.insert(at, effect).is_some_and(|old| old != effect)
    })
}

/// Keep a stable order even when independent Codex turns finish out of order.
fn combine(
    index: &mut Inventory,
    revision: &str,
    parts: Vec<(Assessment, Vec<Surface>)>,
    mut gaps: Vec<String>,
) -> Assessment {
    let mut summary = String::new();
    let mut views = BTreeMap::<String, Vec<Operation>>::new();
    let mut supplied = Vec::new();
    let mut surfaces: BTreeSet<_> = index.surfaces.iter().map(|s| s.id.clone()).collect();
    for (part, extra) in parts {
        if summary.is_empty() {
            summary = part.summary;
        }
        gaps.extend(part.gaps);
        for op in part.operations {
            views.entry(op.id.clone()).or_default().push(op);
        }
        supplied.extend(part.answers);
        for s in extra {
            if surfaces.insert(s.id.clone()) {
                index.surfaces.push(s);
            }
        }
    }
    let mut operations = Vec::with_capacity(views.len());
    let mut displaced = BTreeMap::<String, BTreeSet<String>>::new();
    for (_, mut group) in views {
        let conflict = conflicting_effects(&group);
        // Lead with a supported observation. Keep other views, including
        // unknowns and their conditions, in the shared Q1 answer.
        group.sort_by_key(|op| op.basis == "unknown");
        let mut group = group.into_iter();
        let mut op = group.next().unwrap();
        for other in group {
            if other.area != op.area && other.area != "product" {
                displaced
                    .entry(other.area)
                    .or_default()
                    .insert(op.id.clone());
            }
            extend_unique(&mut op.evidence, other.evidence);
            extend_unique(&mut op.surface_ids, other.surface_ids);
            extend_unique(&mut op.questions, other.questions);
            extend_unique(&mut op.configurations, other.configurations);
        }
        if conflict {
            op.basis = "conflicting".into();
            gaps.push(format!(
                "Reconcile the expected effects for {} before specifying a check.",
                op.id
            ));
        }
        operations.push(op);
    }
    let mut answers = link_answers(supplied, &displaced, &operations);
    for op in &operations {
        // An answer from another group can close an earlier omission.
        for id in &op.questions {
            if !answers.contains_key(&(op.id.clone(), id.clone()))
                && !answers.contains_key(&(op.area.clone(), id.clone()))
            {
                gaps.push(format!("{id} remains unexamined for {}.", op.id));
            }
        }
        if op.basis == "conflicting"
            && let Some(row) = answers.get_mut(&(op.id.clone(), "Q1".into()))
        {
            row.status = "conflicting".into();
            if row.unresolved.is_empty() {
                row.unresolved = "Which effect is required for this task?".into();
            }
        }
    }
    let answers: Vec<_> = answers.into_values().collect();
    for q in QUESTIONS.iter().filter(|q| q.id.starts_with('P')) {
        if !answers
            .iter()
            .any(|a| a.subject == "product" && a.question_id == q.id)
        {
            gaps.push(format!("{} remains unexamined for the product.", q.id));
        }
    }
    let examined = operations
        .iter()
        .flat_map(|op| &op.surface_ids)
        .collect::<BTreeSet<_>>();
    for s in &index.surfaces {
        if !examined.contains(&s.id) {
            gaps.push(format!(
                "{} at {}:{} has no assessed task.",
                s.id, s.path, s.line
            ));
        }
    }
    if operations.is_empty() {
        gaps.push("No product behavior was established.".into());
    }
    Assessment {
        schema_version: 1,
        source_revision: revision.into(),
        summary,
        operations,
        answers,
        gaps,
    }
}

/// Inventory the product from scratch. The input includes neither existing
/// test records nor earlier assessments, even when test access is allowed.
pub async fn understand(ctx: &Stage) -> Result<Output> {
    ctx.progress(0, 0, "Discovering product entry points");
    let index = Arc::new(discover(ctx, true).await?);
    let mut work = product_batches(&index, ctx.remaining());
    if work.is_empty()
        && (ctx.project.inputs.as_array().is_some_and(|v| !v.is_empty())
            || !ctx.project.notes.trim().is_empty())
    {
        work.push(Batch::default());
    }
    let mut gaps = Vec::new();
    for batch in work.drain(ctx.remaining().min(work.len())..) {
        gaps.push(format!(
            "Turn limit. Unexamined files: {}",
            batch.paths.join(", ")
        ));
    }
    let total = work.len();
    // Reserve every initial assignment before offering any extra reads.
    let extra_turns = ctx.remaining().saturating_sub(total);
    ctx.progress(
        0,
        total,
        format!(
            "{} candidate surfaces. Assessing product behavior.",
            index.surfaces.len()
        ),
    );
    let mut parts = BTreeMap::new();
    let mut last_error = String::new();
    {
        let mut jobs = stream::iter(work.into_iter().enumerate())
            .map(|(ordinal, batch)| {
                let scan = index.clone();
                async move {
                    let name = batch
                        .paths
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "Product inputs".into());
                    let result = review(ctx, scan, ordinal, batch, ordinal < extra_turns).await;
                    (ordinal, name, result)
                }
            })
            .buffer_unordered(ctx.project.parallel.max(1));
        let mut count = 0;
        while let Some((ordinal, name, result)) = jobs.next().await {
            ensure!(!ctx.stopped(), "Assessment stopped");
            count += 1;
            match result {
                Ok(part) => {
                    parts.insert(ordinal, part);
                }
                Err(error) => {
                    // Transport diagnostics belong in workflow state, not Git.
                    last_error = airstrike_discovery::redact(&error.to_string());
                    gaps.push(format!("Could not assess the group starting with {name}."));
                }
            }
            ctx.progress(
                count,
                total,
                format!("Assessed {count} of {total} product groups"),
            );
        }
    }
    // Do not advance to planning with a failed model connection.
    if total != 0 && parts.is_empty() {
        anyhow::bail!("All product assignments failed. {last_error}");
    }
    let mut index = Arc::into_inner(index).expect("all workers completed");
    let assessment = combine(
        &mut index,
        &ctx.project.source_revision,
        parts.into_values().collect(),
        gaps,
    );
    let mut output = Output {
        message: format!(
            "{} tasks from {} surfaces. {} answers. {} assessment gaps.",
            assessment.operations.len(),
            index.surfaces.len(),
            assessment.answers.len(),
            assessment.gaps.len()
        ),
        gaps: assessment.gaps.clone(),
        ..Output::default()
    };
    output.put_json(INVENTORY_PATH, &index)?;
    output.put_json(ASSESSMENT_PATH, &assessment)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use std::fs;
    use tokio::sync::mpsc;

    #[test]
    fn separate_observations_are_not_competing_effects() {
        let view = |where_: &str, effect: &str| Operation {
            id: "save".into(),
            actor: "Editor".into(),
            action: "Save".into(),
            expected: effect.into(),
            observation: where_.into(),
            basis: "current behavior".into(),
            ..Default::default()
        };
        let request = view("Reply", "Accepted");
        let saved = view("Next session", "New title");
        let mut refused = view("Reply", "Refused");
        refused.actor = "Reader".into();
        let mut views = vec![request, saved, refused];
        assert!(!conflicting_effects(&views));
        let mut offline = view("Next session", "Previous title");
        offline.configurations.push("offline".into());
        views.push(offline);
        assert!(!conflicting_effects(&views));
        views.push(view("Next session", "Previous title"));
        assert!(conflicting_effects(&views));
        views[0].basis = "conflicting".into();
        assert!(conflicting_effects(&views[..2]));
    }

    #[test]
    fn merged_area_sources_follow_the_assigned_task_across_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut parts = vec![];
        for platform in ["first", "second"] {
            let write = format!("{platform}_write.py");
            let read = format!("{platform}_read.py");
            for name in [&write, &read] {
                fs::write(dir.path().join(name), "pass\n").unwrap();
            }
            let part = Assessment {
                operations: vec![Operation {
                    id: platform.into(),
                    area: "Storage".into(),
                    evidence: vec![format!("{write}:1")],
                    questions: vec!["Q5".into()],
                    ..Default::default()
                }],
                answers: vec![Answer {
                    subject: "Storage".into(),
                    question_id: "Q5".into(),
                    evidence: vec![format!("{write}:1"), format!("{read}:1")],
                    ..Default::default()
                }],
                ..Default::default()
            };
            parts.push((part, vec![]));
        }
        let mut index = airstrike_discovery::scan(dir.path(), &Default::default()).unwrap();
        let merged = combine(&mut index, "v1", parts, vec![]);
        assert_eq!(merged.answers.len(), 1);
        assert_eq!(merged.answers[0].evidence.len(), 4);
        let stored = serde_json::to_vec(&merged).unwrap();
        let saved = serde_json::from_slice(&stored).unwrap();
        let mut anchors = BTreeMap::from([("second_write.py", BTreeSet::from([1]))]);
        crate::evidence::add_task_sources(&index, &saved, ["second"].into_iter(), &mut anchors);
        assert_eq!(
            anchors.into_keys().collect::<Vec<_>>(),
            ["second_read.py", "second_write.py"]
        );
    }

    #[test]
    fn competing_effects_have_one_review_address_with_both_sources() {
        let part = |expected: &str, source: &str| Assessment {
            operations: vec![Operation {
                id: "task".into(),
                expected: expected.into(),
                evidence: vec![source.into()],
                ..Default::default()
            }],
            answers: vec![Answer {
                subject: "task".into(),
                question_id: "Q1".into(),
                status: "supported".into(),
                answer: expected.into(),
                evidence: vec![source.into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let result = combine(
            &mut Inventory::default(),
            "v2",
            vec![
                (part("Refused.", "a.py:1"), vec![]),
                (part("Accepted.", "b.py:1"), vec![]),
            ],
            vec![],
        );
        assert_eq!(result.operations[0].basis, "conflicting");
        assert_eq!(result.answers.len(), 1);
        assert_eq!(result.answers[0].status, "conflicting");
        assert_eq!(result.answers[0].answer, "Refused.\nAccepted.");
        assert_eq!(result.answers[0].evidence, ["a.py:1", "b.py:1"]);
    }

    #[test]
    fn shared_answers_follow_a_task_when_views_use_different_areas() {
        let task = |id: &str, area: &str| Operation {
            id: id.into(),
            area: area.into(),
            questions: vec!["Q5".into(), "Q8".into()],
            ..Default::default()
        };
        let claim = |subject: &str, question: &str, status: &str, text: &str| Answer {
            subject: subject.into(),
            question_id: question.into(),
            status: status.into(),
            answer: text.into(),
            evidence: vec![format!("{subject}.rs:1")],
            ..Default::default()
        };
        let edit = Assessment {
            operations: vec![task("save", "Editor"), task("close", "Editor")],
            answers: vec![claim("save", "P4", "supported", "Local folders")],
            ..Default::default()
        };
        let disk = Assessment {
            operations: vec![task("save", "Storage"), task("copy", "Storage")],
            answers: vec![claim("Storage", "Q5", "supported", "Read the new file")],
            ..Default::default()
        };
        let remote = Assessment {
            operations: vec![task("save", "Sync")],
            answers: vec![
                claim("Sync", "P4", "conflicting", "Remote support disputed"),
                Answer {
                    unresolved: "Who releases the lock?".into(),
                    ..claim("Sync", "Q8", "unknown", "")
                },
            ],
            ..Default::default()
        };
        let overview = Assessment {
            operations: vec![task("save", "product")],
            answers: vec![claim("product", "P4", "supported", "All supported builds")],
            ..Default::default()
        };
        let result = combine(
            &mut Inventory::default(),
            "v2",
            vec![
                (edit, vec![]),
                (disk, vec![]),
                (remote, vec![]),
                (overview, vec![]),
            ],
            vec![],
        );
        let get = |subject: &str, question: &str| {
            result
                .answers
                .iter()
                .find(|r| r.subject == subject && r.question_id == question)
        };
        let p4 = get("save", "P4").unwrap();
        assert_eq!(p4.status, "conflicting");
        assert_eq!(p4.evidence, ["save.rs:1", "Sync.rs:1"]);
        assert!(p4.answer.contains("Sync — Remote support disputed"));
        assert_eq!(
            get("save", "Q8").unwrap().unresolved,
            "Sync — Who releases the lock?"
        );
        assert!(get("Sync", "P4").is_none());
        assert!(get("product", "P4").is_some());
        assert!(get("Storage", "Q5").is_some());
        assert!(get("save", "Q5").is_some());
        assert!(get("Editor", "Q5").is_none());
        assert!(
            result
                .gaps
                .contains(&"Q5 remains unexamined for close.".into())
        );
        assert!(!result.gaps.iter().any(|g| g.ends_with("for save.")));
    }

    #[tokio::test]
    async fn zero_turns_still_deliver_a_blind_inventory_and_account_for_omissions() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("product");
        fs::create_dir_all(source.join("tests")).unwrap();
        fs::write(source.join("app.rs"), "pub fn save() {}").unwrap();
        fs::write(source.join("tests/withheld.rs"), "pub fn withheld() {}").unwrap();
        fs::write(root.path().join("prior.json"), "ignored").unwrap();
        let ctx = Stage::new(
            "understand",
            Project {
                name: "Sample".into(),
                inspect_tests: true,
                source_revision: "rev".into(),
                ..Default::default()
            },
            Some(source),
            root.path().into(),
            String::new(),
            json!(null),
            Client::new(root.path()),
            0,
            mpsc::unbounded_channel().0,
        );
        let copy = ctx.clone();
        let result = tokio::spawn(async move { understand(&copy).await })
            .await
            .unwrap()
            .unwrap();
        let saved = &result.files[INVENTORY_PATH];
        let inventory: Inventory = serde_json::from_str(saved).unwrap();
        assert!(inventory.blind);
        assert_eq!(inventory.files.len(), 1);
        assert!(!saved.contains("withheld.rs"));
        assert!(
            inventory
                .surfaces
                .iter()
                .all(|s| result.gaps.iter().any(|g| g.contains(&s.id)))
        );
        assert!(result.gaps.iter().any(|g| g.contains("Turn limit")));
        assert_eq!(ctx.spent(), 0);
        let assessment: Assessment = serde_json::from_str(&result.files[ASSESSMENT_PATH]).unwrap();
        assert!(assessment.operations.is_empty());
        assert_eq!(assessment.source_revision, "rev");
    }
}
