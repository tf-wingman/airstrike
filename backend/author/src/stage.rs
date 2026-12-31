//! Implement selected case families in priority order. A worker describes
//! product actions. The backend validates the proposal and owns every write.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_discovery::redact;
use airstrike_harness::{MAX_CASE_BATCH, Output, Stage, group_cases};
use airstrike_planner::{Plan, SCOPE_PATH};
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use serde_json::Value;

use crate::{
    Assignment, prompt,
    proposal::{self, Proposal},
    render, reporting,
};

/// Paths in the frozen test snapshot. A repeated delivery can reuse identical
/// support files but cannot overwrite an edited implementation.
#[derive(Default)]
struct Drafts {
    paths: BTreeSet<String>,
    out: Output,
    preserved: usize,
    manual: usize,
    written: usize,
}

impl Drafts {
    fn load(&mut self, ctx: &Stage, plan: &Plan) -> Result<Vec<Assignment>> {
        for dir in ["tests", "fixtures", "bindings", "profiles"] {
            self.paths.extend(ctx.list(dir)?);
        }
        let selected = crate::selection::selected(ctx, plan, &mut self.out.gaps)?;
        let mut prior = crate::prior::Prior::load(ctx, &self.paths, &selected, &mut self.out.gaps)?;
        self.out.files.append(&mut prior.restored_helpers);
        let mut jobs = vec![];
        let suites: BTreeSet<_> = ctx.list("suites")?.into_iter().collect();
        for case in selected {
            let id = case.id.clone();
            match prior.prepare(ctx, case) {
                Ok(mut job) => {
                    let suite_path = format!("suites/{}.json", job.case.suite_id);
                    if !id.starts_with("journey.")
                        && suites.contains(&suite_path)
                        && let Err(e) = ctx
                            .json::<airstrike_cases::Suite>(&suite_path)
                            .and_then(|suite| job.include_suite(suite))
                    {
                        self.out
                            .gaps
                            .push(redact(&format!("{id} / {suite_path} needs review. {e}")));
                        continue;
                    }
                    prior.restrict(&mut job);
                    self.preserved += job.preserved;
                    self.manual += job.manual;
                    self.out.gaps.append(&mut job.gaps);
                    if !job.automated.is_empty() {
                        jobs.push(job);
                    }
                }
                Err(e) => self
                    .out
                    .gaps
                    .push(redact(&format!("{id} needs review. {e}"))),
            }
        }
        Ok(jobs)
    }

    fn deliver(
        &mut self,
        ctx: &Stage,
        job: &Assignment,
        index: &airstrike_discovery::Inventory,
        records: &[Value],
    ) -> Result<()> {
        let mut matching = records.iter().filter(|p| p["case_id"] == job.case.id);
        let raw = matching
            .next()
            .context("No implementation record for this family.")?;
        ensure!(
            matching.next().is_none(),
            "Return only one record for the family."
        );
        let proposal: Proposal =
            serde_json::from_value(raw.clone()).context("Invalid proposal fields.")?;
        let targets: Vec<_> = ctx
            .project
            .targets
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["id"].as_str().or_else(|| t.as_str()))
            .collect();
        let result = render::render(job, &proposal, &targets)?;
        crate::cargo::verify(ctx.source.as_deref(), index, &proposal.crates)?;
        // Compare every touched profile and binding byte for byte. A repair
        // omitted from this proposal stays a gap without blocking other rows.
        for (path, data) in &result.files {
            if self.paths.contains(path) {
                ensure!(
                    ctx.read(path)? == *data,
                    "Preserve the existing asset at {path}."
                );
            }
            ensure!(
                self.out.files.get(path).is_none_or(|s| s == data),
                "Conflicting output at {path}."
            );
        }
        self.out.files.extend(
            result
                .files
                .into_iter()
                .filter(|(path, _)| !self.paths.contains(path)),
        );
        self.out.gaps.extend(result.gaps);
        self.written += proposal.rows.len();
        Ok(())
    }
}

async fn write(
    ctx: &Stage,
    plan: &Plan,
    index: &prompt::Evidence,
    batch: &[&Assignment],
    errors: &BTreeMap<String, String>,
    follow_up: bool,
) -> Result<Vec<Value>> {
    let label = if errors.is_empty() {
        "implement"
    } else {
        "repair-implementation"
    };
    let item = format!("{label}-{}", batch[0].case.id);
    let mut work = prompt::work(ctx.source.as_deref(), index, plan, batch, errors);
    let methods = prompt::methods(batch);
    let schema = proposal::schema();
    let mut reply = ctx
        .ask(&item, prompt::INSTRUCTIONS, &methods, &work, &schema)
        .await?;
    if follow_up
        && let Some(root) = ctx.source.as_deref()
        && prompt::supplement(root, index, &mut work, &reply)
        && let Ok(extra) = ctx
            .ask(
                &format!("{item} definitions"),
                prompt::INSTRUCTIONS,
                &methods,
                &work,
                &schema,
            )
            .await
        && let Some(rows) = reply["implementations"].as_array_mut()
    {
        proposal::fill_unbound(rows, &extra);
    }
    Ok(serde_json::from_value(reply["implementations"].take())?)
}

/// Supply one fixed assignment per family. Validate each reply independently.
/// The second round only corrects invalid records and uses leftover turns.
pub async fn implement(ctx: &Stage) -> Result<Output> {
    ensure!(!ctx.stopped(), "Implementation stopped.");
    let plan: Plan = ctx.json(SCOPE_PATH)?;
    ensure!(
        plan.schema_version == 1
            && plan.catalog_version == airstrike_methods::VERSION
            && plan.source_revision == ctx.project.source_revision,
        "Refresh scope for this product revision and method catalog."
    );
    let mut state = Drafts::default();
    let tasks = state.load(ctx, &plan)?;
    let total = tasks.len();
    ctx.progress(
        0,
        total,
        "Prepare native test assignments and the report layout.",
    );
    let writer = ctx.case_turns();
    reporting::prepare(ctx, &plan, &mut state.out, total.div_ceil(MAX_CASE_BATCH)).await?;
    let stage = ctx.clone();
    let index = if total > 0 && writer.available() {
        tokio::task::spawn_blocking(move || prompt::index(&stage)).await??
    } else {
        prompt::Evidence::default()
    };
    let mut jobs: Vec<_> = tasks.iter().collect();
    let mut corrections = BTreeMap::new();
    let mut completed = 0;
    let mut attempted = false;
    let mut validated = false;
    for round in 0..2 {
        if jobs.is_empty() {
            break;
        }
        let turns = ctx.remaining();
        let retry_slots = (round > 0 || state.preserved > 0).then_some(ctx.project.parallel);
        let size = group_cases(&mut jobs, turns, retry_slots, |job| &job.case.suite_id);
        // Reserve a first answer for every batch before permitting extra reads.
        let follow_up = round == 0 && jobs.len().div_ceil(size) <= turns / 2;
        let mut again = BTreeMap::new();
        {
            let mut pending = writer.batches(&jobs, size, |stage, batch| {
                write(stage, &plan, &index, batch, &corrections, follow_up)
            });
            while let Some((batch, reply)) = pending.next().await {
                ensure!(!ctx.stopped(), "Implementation stopped.");
                let Some(reply) = reply else {
                    for job in batch {
                        let reason = corrections
                            .get(&job.case.id)
                            .map(String::as_str)
                            .unwrap_or("No writer turns remain.");
                        state.out.gaps.push(format!("{} / {reason}", job.case.id));
                        completed += 1;
                    }
                    continue;
                };
                attempted = true;
                match reply {
                    Ok(records) => {
                        for job in batch {
                            if let Err(err) = state.deliver(ctx, job, &index.files, &records) {
                                let reason = redact(&err.to_string());
                                if round == 0 {
                                    again.insert(job.case.id.clone(), reason);
                                    continue;
                                }
                                state.out.gaps.push(format!("{} / {reason}", job.case.id));
                            } else {
                                // A precise, justified "no native binding" is a valid decision.
                                validated = true;
                            }
                            completed += 1;
                        }
                        if records
                            .iter()
                            .any(|r| !batch.iter().any(|job| r["case_id"] == job.case.id))
                        {
                            state.out.gaps.push("A writer returned an unassigned case. No changes from that case were applied.".into());
                        }
                    }
                    Err(_) => {
                        for job in batch {
                            state.out.gaps.push(format!(
                                "{} / No complete writer response. See the workflow event.",
                                job.case.id
                            ));
                            completed += 1;
                        }
                    }
                }
                ctx.progress(
                    completed,
                    total,
                    format!("Validated {} new variant bindings.", state.written),
                );
            }
        }
        // Corrections have their own budget. Restore the original priority.
        jobs = tasks
            .iter()
            .filter(|job| again.contains_key(&job.case.id))
            .collect();
        corrections = again;
    }
    ensure!(!ctx.stopped(), "Implementation stopped.");
    ensure!(
        !attempted || validated,
        "No writer returned a valid result. {}",
        state
            .out
            .gaps
            .last()
            .map(String::as_str)
            .unwrap_or("Review the workflow events.")
    );
    state.out.message = format!(
        "{} new variant bindings, {} retained bindings, {} manual checks. No tests started.",
        state.written, state.preserved, state.manual
    );
    ctx.progress(total, total, &state.out.message);
    Ok(state.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assignment::tests::sample, proposal::tests::proposal};
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use airstrike_planner::{Budget, Obligation};
    use airstrike_report::{DEFAULT_TEMPLATE, TEMPLATE_PATH};
    use serde_json::json;
    use std::fs;
    use tokio::sync::mpsc;

    #[test]
    fn group_writer_contexts_only_within_the_turn_budget() {
        let tasks: Vec<_> = ["z", "a", "z", "b", "a", "z", "z", "a"]
            .into_iter()
            .enumerate()
            .map(|(i, suite)| {
                let mut case = sample();
                case.id = format!("job-{i}");
                case.suite_id = suite.into();
                Assignment::prepare(case, &[], |_| unreachable!()).unwrap()
            })
            .collect();
        let mut jobs: Vec<_> = tasks.iter().collect();
        assert_eq!(group_cases(&mut jobs, 1, None, |job| &job.case.suite_id), 6);
        let ids: Vec<_> = jobs.iter().map(|job| job.case.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "job-0", "job-2", "job-5", "job-1", "job-4", "job-3", "job-6", "job-7"
            ]
        );
    }

    fn snapshot() -> (tempfile::TempDir, Stage, Plan) {
        let root = tempfile::tempdir().unwrap();
        for dir in ["scope", "cases", "templates"] {
            fs::create_dir(root.path().join(dir)).unwrap();
        }
        let ctx = Stage::new(
            "implement",
            Project {
                source_revision: "build".into(),
                targets: json!([{"id":"local"}]),
                max_cases: 8,
                ..Project::default()
            },
            None,
            root.path().into(),
            String::new(),
            Value::Null,
            Client::new(root.path()),
            0,
            mpsc::unbounded_channel().0,
        );
        let plan = Plan {
            schema_version: 1,
            inputs_sha256: None,
            source_revision: "build".into(),
            test_revision: "frozen".into(),
            catalog_version: 1,
            budget: Budget {
                max_cases: 8,
                runner_secs: 60,
                estimated_secs: 5,
                unpriced: 0,
            },
            obligations: vec![Obligation {
                id: "save".into(),
                selected: true,
                decision: "include".into(),
                ..Default::default()
            }],
            selected: vec!["save".into()],
            required_obligations: vec![],
            gaps: vec![],
        };
        let mut case = sample();
        case.obligation_ids = vec!["save".into()];
        for (name, data) in [("cases/save.json", json!(case)), (SCOPE_PATH, json!(plan))] {
            fs::write(root.path().join(name), data.to_string()).unwrap();
        }
        fs::write(root.path().join(TEMPLATE_PATH), DEFAULT_TEMPLATE).unwrap();
        (root, ctx, plan)
    }

    fn valid_bindings(output: &Output) -> Value {
        let rows: Vec<_> = output
            .files
            .iter()
            .filter(|(p, _)| p.starts_with("bindings/"))
            .flat_map(|(_, s)| serde_json::from_str::<Vec<Value>>(s).unwrap())
            .collect();
        json!({"valid_bindings":rows})
    }

    #[test]
    fn hold_only_the_family_whose_plan_expectation_changed() {
        use airstrike_design::{DESIGN_PATH, Design, Link};

        let (root, ctx, mut plan) = snapshot();
        let mut save = ctx
            .json::<airstrike_cases::Case>("cases/save.json")
            .unwrap();
        save.guarantee = "Keep the submitted title".into();
        save.basis = "Save contract".into();
        save.risk = "Lost title".into();
        save.failure_check = "title".into();
        save.steps[0].checks.truncate(1);
        let row = &mut plan.obligations[0];
        row.suite = "Documents".into();
        row.method.clone_from(&save.method);
        row.implementation.clone_from(&save.implementation);
        row.observations = vec!["saved".into()];
        row.expected.clone_from(&save.guarantee);
        let mut design = Design::new(plan.source_revision.clone());
        let link = Link {
            obligation_id: "save".into(),
            variant_ids: vec!["named".into(), "empty".into()],
            check_ids: vec!["title".into()],
        };
        design.confirm_links(&save, &plan, vec![link]).unwrap();
        fs::write(root.path().join("cases/save.json"), json!(save).to_string()).unwrap();
        fs::create_dir(root.path().join("inventories")).unwrap();
        let path = root.path().join(DESIGN_PATH);
        fs::write(&path, json!(design).to_string()).unwrap();
        assert_eq!(Drafts::default().load(&ctx, &plan).unwrap().len(), 1);

        plan.obligations[0].expected = "Trim the submitted title".into();
        let cases = BTreeMap::from([(save.id.clone(), save)]);
        assert!(
            design
                .pending(&plan, &cases, &BTreeMap::new(), false)
                .unwrap()
                .is_empty()
        );
        assert_eq!(design.gaps.len(), 1);
        fs::write(path, json!(design).to_string()).unwrap();

        let mut draft = sample();
        draft.id = "copy".into();
        draft.obligation_ids = vec!["copy".into()];
        fs::write(
            root.path().join("cases/copy.json"),
            json!(draft).to_string(),
        )
        .unwrap();
        plan.selected.push("copy".into());
        plan.obligations.push(Obligation {
            id: "copy".into(),
            selected: true,
            decision: "include".into(),
            ..Default::default()
        });
        let mut state = Drafts::default();
        let jobs = state.load(&ctx, &plan).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].case.id, "copy");
        assert!(
            state
                .out
                .gaps
                .iter()
                .any(|gap| gap.contains("save.json") && gap.contains("expectations"))
        );
    }

    #[test]
    fn a_journey_gets_one_binding_and_uses_only_selected_source_revisions() {
        let (root, mut ctx, mut plan) = snapshot();
        ctx.project.max_cases = 1;
        let mut source = sample();
        source.obligation_ids.push("save".into());
        source.steps[0].checks.truncate(1);
        source.steps[0].inputs.push("title".into());
        source.steps[0].captures.push("key".into());
        fs::write(
            root.path().join("cases/save.json"),
            json!(source).to_string(),
        )
        .unwrap();
        fs::create_dir(root.path().join("suites")).unwrap();
        fs::write(
            root.path().join("suites/docs.json"),
            json!({
                "schema_version":1,"revision":2,"id":"docs","title":"Docs",
                "purpose":"Title persistence","setup":"Private editor","boundary":"Service",
                "case_ids":["save"]
            })
            .to_string(),
        )
        .unwrap();
        fs::create_dir(root.path().join("procedures")).unwrap();
        let path = root.path().join("procedures/reuse.json");
        let mut procedure = json!({
            "schema_version":1, "revision":5, "id":"reuse", "title":"Use the earlier key",
            "setup":"One shared editor", "cleanup":"Delete the two test records",
            "interface":"Service", "outcome":"The second title matches the first key",
            "steps":[
                {"case_id":"save","revision":3,"variant_id":"named","step_id":"send",
                 "before":"ready","after":"saved"},
                {"case_id":"save","revision":3,"variant_id":"empty","step_id":"send",
                 "before":"saved","after":"copied","bindings":{"title":"1.key"}}
            ]
        });
        fs::write(&path, procedure.to_string()).unwrap();
        let mut state = Drafts::default();
        let jobs = state.load(&ctx, &plan).unwrap();
        assert!(state.out.gaps.is_empty(), "{:?}", state.out.gaps);
        assert_eq!(jobs.len(), 2);
        let journey = &jobs[1];
        assert_eq!(journey.case.id, "journey.reuse");
        assert!(journey.case.obligation_ids.is_empty());
        assert_eq!(journey.case.setup, "One shared editor");
        assert_eq!(journey.automated["default"], ["1.title", "2.title"]);
        let work = prompt::work(
            None,
            &prompt::Evidence::default(),
            &plan,
            &[journey],
            &BTreeMap::new(),
        );
        assert_eq!(work["obligations"][0]["id"], "save");

        let mut response = proposal();
        response["case_id"] = json!("journey.reuse");
        response["revision"] = json!(5);
        response["rows"] =
            json!([{"variant_id":"default","check_ids":["1.title","2.title"],"targets":[]}]);
        response["code"] = json!(
            "def exercise(probe):\n    title,key = save(probe.inputs['1.title'])\n    probe.capture('1','key',key)\n    probe.check('1.title', title)\n    probe.check('2.title', save(key)[0])"
        );
        state
            .deliver(&ctx, journey, &Default::default(), &[response])
            .unwrap();
        assert_eq!(state.written, 1);
        assert!(
            !state
                .out
                .files
                .keys()
                .any(|p| p.starts_with("cases/") || p.starts_with("procedures/"))
        );
        let read = |suffix: &str| -> Value {
            let data = state
                .out
                .files
                .iter()
                .find(|(p, _)| p.contains(suffix))
                .unwrap();
            serde_json::from_str(data.1).unwrap()
        };
        let binding = read("bindings/");
        assert_eq!(binding[0]["case_id"], "journey.reuse");
        assert_eq!(binding[0]["revision"], 5);
        let rows = read("rows.json");
        assert_eq!(rows["default"]["checks"]["2.title"]["output"], "1.key");
        assert_eq!(
            rows["default"]["inputs"],
            json!({"1.title":"New","2.title":{"$output":"1.key"}})
        );

        source.obligation_ids.push("excluded".into());
        let save = root.path().join("cases/save.json");
        fs::write(&save, json!(source).to_string()).unwrap();
        let mut mixed = Drafts::default();
        assert!(mixed.load(&ctx, &plan).unwrap().is_empty());
        assert!(
            mixed
                .out
                .gaps
                .iter()
                .any(|g| g.contains("excluded outside"))
        );
        assert!(mixed.out.gaps.iter().any(|g| g.contains("reuse.json")));
        source.obligation_ids.pop();
        fs::write(save, json!(source).to_string()).unwrap();

        procedure["steps"][0]["revision"] = json!(2);
        fs::write(path, procedure.to_string()).unwrap();
        let mut stale = Drafts::default();
        assert_eq!(stale.load(&ctx, &plan).unwrap().len(), 1);
        assert!(
            stale
                .out
                .gaps
                .iter()
                .any(|g| g.contains("reuse.json") && g.contains("revision 2"))
        );
        plan.selected.clear();
        plan.obligations[0].selected = false;
        let mut outside = Drafts::default();
        assert!(outside.load(&ctx, &plan).unwrap().is_empty());
        plan.selected.push("save".into());
        assert!(outside.load(&ctx, &plan).is_err());
    }

    #[tokio::test]
    async fn exhausted_budget_marks_omissions_without_creating_code_or_replacing_reports() {
        let (_root, ctx, _plan) = snapshot();
        let copy = ctx.clone();
        let out = tokio::spawn(async move { implement(&copy).await })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ctx.spent(), 0);
        assert!(out.files.is_empty());
        assert!(out.gaps.iter().any(|g| g.contains("No writer turns")));
        assert!(out.message.contains("2 manual checks"));
    }

    #[tokio::test]
    async fn a_total_transport_failure_is_retryable() {
        let (root, previous, _) = snapshot();
        let client = Client::new(root.path()).program(root.path().join("missing-app-server"));
        let stage = Stage::new(
            "implement",
            previous.project,
            None,
            root.path().into(),
            String::new(),
            Value::Null,
            client,
            1,
            mpsc::unbounded_channel().0,
        );
        let error = implement(&stage).await.unwrap_err();
        assert_eq!(stage.spent(), 1);
        assert!(error.to_string().contains("No writer"));
    }

    #[tokio::test]
    async fn stale_scope_or_stop_cannot_launch_a_writer() {
        let (_root, mut ctx, _) = snapshot();
        ctx.project.source_revision = "another-build".into();
        assert!(implement(&ctx).await.is_err());
        ctx.project.source_revision = "build".into();
        ctx.stop();
        assert!(implement(&ctx).await.is_err());
        assert_eq!(ctx.spent(), 0);
    }

    #[test]
    fn reject_stale_records_and_preserve_edited_files_atomically() {
        let (root, ctx, plan) = snapshot();
        let mut state = Drafts::default();
        let job = state.load(&ctx, &plan).unwrap().remove(0);
        let mut wrong = proposal();
        wrong["revision"] = json!(1);
        assert!(
            state
                .deliver(&ctx, &job, &Default::default(), &[wrong])
                .is_err()
        );
        assert!(
            state
                .deliver(&ctx, &job, &Default::default(), &[proposal(), proposal()])
                .is_err()
        );
        assert!(state.out.files.is_empty());
        state
            .deliver(&ctx, &job, &Default::default(), &[proposal()])
            .unwrap();
        let path = state
            .out
            .files
            .keys()
            .find(|p| p.ends_with("rows.json"))
            .unwrap();
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "human edit").unwrap();
        let mut again = Drafts::default();
        again.load(&ctx, &plan).unwrap();
        assert!(
            again
                .deliver(&ctx, &job, &Default::default(), &[proposal()])
                .is_err()
        );
        assert!(again.out.files.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "human edit");
    }

    #[test]
    fn hold_damaged_bindings_without_stopping_independent_assignments() {
        let (root, ctx, plan) = snapshot();
        let bindings = root.path().join("bindings");
        fs::create_dir(&bindings).unwrap();
        fs::write(bindings.join("unreadable.json"), "[").unwrap();
        let broken = json!([{"case_id":"save","revision":3,"variant_id":"named"}]).to_string();
        fs::write(bindings.join("custom.json"), &broken).unwrap();

        let mut state = Drafts::default();
        let job = state.load(&ctx, &plan).unwrap().remove(0);
        for (file, reason) in [
            ("bindings/unreadable.json", "No selected variant"),
            ("bindings/custom.json", "on hold"),
        ] {
            assert!(
                state
                    .out
                    .gaps
                    .iter()
                    .any(|gap| gap.contains(file) && gap.contains(reason))
            );
        }
        assert!(!job.automated.contains_key("named"));
        assert_eq!(job.automated["empty"], ["title"]);
        state
            .deliver(&ctx, &job, &Default::default(), &[proposal()])
            .unwrap();
        assert!(!state.out.files.contains_key("bindings/custom.json"));
        assert!(!state.out.files.contains_key("bindings/unreadable.json"));
        assert_eq!(
            fs::read_to_string(bindings.join("custom.json")).unwrap(),
            broken
        );

        // The generated path still identifies the family after a truncated write.
        let path = state
            .out
            .files
            .keys()
            .find(|p| p.starts_with("bindings/"))
            .unwrap();
        fs::write(root.path().join(path), "[").unwrap();
        let mut held = Drafts::default();
        assert!(held.load(&ctx, &plan).unwrap().is_empty());
        assert!(held.out.gaps.iter().any(|gap| gap.contains(path)));
        assert_eq!(held.preserved, 0);
    }

    #[test]
    fn recover_the_exact_missing_helper_and_hold_an_edited_copy() {
        for (runner, code) in [
            (
                "pytest",
                "def exercise(probe):\n    probe.check('title', read_title())",
            ),
            (
                "cargo",
                r#"fn exercise(probe: &Probe) { probe.check("title", "null", true); }"#,
            ),
            (
                "playwright",
                "async function exercise(probe, page) { probe.check('title', await page.title()) }",
            ),
        ] {
            let (root, mut ctx, plan) = snapshot();
            let mut state = Drafts::default();
            let job = state.load(&ctx, &plan).unwrap().remove(0);
            let mut reply = proposal();
            reply["runner"] = json!(runner);
            reply["code"] = json!(code);
            state
                .deliver(&ctx, &job, &Default::default(), &[reply])
                .unwrap();
            ctx.evidence = valid_bindings(&state.out);
            let (helper, text) = state
                .out
                .files
                .iter()
                .find(|(path, _)| path.starts_with("tests/support/"))
                .unwrap();
            for (path, data) in &state.out.files {
                let file = root.path().join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                if path != helper {
                    fs::write(file, data).unwrap();
                }
            }

            let mut retry = Drafts::default();
            retry.load(&ctx, &plan).unwrap();
            assert_eq!(retry.preserved, 1, "{runner}");
            assert_eq!(retry.out.files.get(helper), Some(text), "{runner}");
            assert_eq!(retry.out.files.len(), 1);

            fs::write(root.path().join(helper), "custom edit").unwrap();
            let mut edited = Drafts::default();
            edited.load(&ctx, &plan).unwrap();
            assert_eq!(edited.preserved, 0, "{runner}");
            assert!(edited.out.gaps.iter().any(|gap| gap.contains(helper)));
            assert!(edited.out.files.is_empty());
        }
    }

    #[test]
    fn only_retain_complete_profiles_for_the_current_case_revision() {
        let (root, mut ctx, plan) = snapshot();
        let mut state = Drafts::default();
        let job = state.load(&ctx, &plan).unwrap().remove(0);
        state
            .deliver(&ctx, &job, &Default::default(), &[proposal()])
            .unwrap();
        let valid = valid_bindings(&state.out);
        let mut rows = None;
        for (path, data) in state.out.files {
            let file = root.path().join(path);
            if file.ends_with("rows.json") {
                rows = Some(file.clone());
            }
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
        }
        let mut unknown = Drafts::default();
        unknown.load(&ctx, &plan).unwrap();
        assert_eq!(unknown.preserved, 0);
        assert!(unknown.out.gaps.iter().any(|g| g.contains("Cannot verify")));

        ctx.evidence = json!({"valid_bindings":[]});
        let mut stale = Drafts::default();
        stale.load(&ctx, &plan).unwrap();
        assert_eq!(stale.preserved, 0);
        assert!(
            stale
                .out
                .gaps
                .iter()
                .any(|g| g.contains("Design inputs changed"))
        );

        ctx.evidence = valid;
        let mut current = Drafts::default();
        current.load(&ctx, &plan).unwrap();
        assert_eq!(current.preserved, 1);
        fs::remove_file(rows.unwrap()).unwrap();
        let mut damaged = Drafts::default();
        damaged.load(&ctx, &plan).unwrap();
        assert_eq!(damaged.preserved, 0);
        assert!(damaged.out.gaps.iter().any(|g| g.contains("rows.json")));

        let mut revised = job.case;
        revised.revision += 1;
        fs::write(
            root.path().join("cases/save.json"),
            json!(revised).to_string(),
        )
        .unwrap();
        let mut fresh = Drafts::default();
        let job = fresh.load(&ctx, &plan).unwrap().remove(0);
        assert_eq!(job.automated.len(), 2);
        assert!(!fresh.out.gaps.iter().any(|g| g.contains("rows.json")));
    }

    #[test]
    fn restore_one_missing_script_when_another_target_still_has_the_variant() -> Result<()> {
        let (root, mut ctx, plan) = snapshot();
        ctx.project.targets = json!(["local", "other"]);
        let mut case: airstrike_cases::Case = ctx.json("cases/save.json")?;
        case.steps[0].checks.truncate(1);
        case.variants.truncate(1);
        fs::write(root.path().join("cases/save.json"), json!(case).to_string())?;

        let mut first = Drafts::default();
        let job = first.load(&ctx, &plan)?.remove(0);
        first.deliver(&ctx, &job, &Default::default(), &[proposal()])?;
        let missing = first
            .out
            .files
            .keys()
            .find(|p| p.contains("/test_"))
            .unwrap()
            .clone();
        first.out.put_json(
            "profiles/other.json",
            &json!({
                "id":"other","schema_version":1,"runner":"pytest","targets":["other"]
            }),
        )?;
        first.out.put_json(
            "bindings/other.json",
            &json!([{
                "profile_id":"other","case_id":"save","revision":3,"variant_id":"empty",
                "native_id":"tests/test_other.py::test_save","check_ids":["title"]
            }]),
        )?;
        first
            .out
            .files
            .insert("tests/test_other.py".into(), "def test_save(): pass".into());
        ctx.evidence = valid_bindings(&first.out);
        for (path, data) in &first.out.files {
            if path != &missing {
                let asset = root.path().join(path);
                fs::create_dir_all(asset.parent().unwrap())?;
                fs::write(asset, data)?;
            }
        }

        let mut retry = Drafts::default();
        let jobs = retry.load(&ctx, &plan)?;
        assert_eq!(retry.preserved, 1);
        assert_eq!(jobs.len(), 1, "{:?}", retry.out.gaps);
        assert!(jobs[0].restore.contains_key("empty"));
        let mut wrong = proposal();
        wrong["rows"][0]["targets"] = json!(["other"]);
        assert!(
            retry
                .deliver(&ctx, &jobs[0], &Default::default(), &[wrong])
                .is_err()
        );
        retry.deliver(&ctx, &jobs[0], &Default::default(), &[proposal()])?;
        assert_eq!(retry.out.files.len(), 1);
        assert_eq!(retry.out.files[&missing], first.out.files[&missing]);
        Ok(())
    }

    #[test]
    fn rebuild_missing_generated_code_but_never_guess_a_missing_profile() {
        let (root, mut ctx, plan) = snapshot();
        let mut state = Drafts::default();
        let job = state.load(&ctx, &plan).unwrap().remove(0);
        state
            .deliver(&ctx, &job, &Default::default(), &[proposal()])
            .unwrap();
        ctx.evidence = valid_bindings(&state.out);
        let mut profile = String::new();
        for (path, data) in state.out.files {
            if path.contains("/test_") {
                continue;
            }
            if path.starts_with("profiles/") {
                profile = path.clone();
            }
            let asset = root.path().join(path);
            fs::create_dir_all(asset.parent().unwrap()).unwrap();
            fs::write(asset, data).unwrap();
        }
        let mut restore = Drafts::default();
        let job = restore.load(&ctx, &plan).unwrap().remove(0);
        assert!(job.restore.contains_key("empty"));
        assert_eq!(restore.preserved, 0);
        // A different variant can ship even if this script cannot be restored.
        let mut partial = Drafts::default();
        partial.load(&ctx, &plan).unwrap();
        let mut independent = proposal();
        independent["rows"][0]["variant_id"] = json!("named");
        partial
            .deliver(&ctx, &job, &Default::default(), &[independent])
            .unwrap();
        assert_eq!(partial.written, 1);
        assert_eq!(
            valid_bindings(&partial.out)["valid_bindings"][0]["variant_id"],
            "named"
        );
        assert!(
            partial
                .out
                .gaps
                .iter()
                .any(|g| g.contains("empty has no implementation"))
        );
        assert!(!partial.out.files.contains_key(&profile));
        let mut changed = proposal();
        changed["rows"][0]["targets"] = json!([]);
        assert!(
            restore
                .deliver(&ctx, &job, &Default::default(), &[changed])
                .is_err()
        );
        restore
            .deliver(&ctx, &job, &Default::default(), &[proposal()])
            .unwrap();
        assert_eq!(restore.out.files.len(), 1);
        assert!(restore.out.files.keys().next().unwrap().contains("/test_"));
        fs::remove_file(root.path().join(profile)).unwrap();
        let mut held = Drafts::default();
        let job = held.load(&ctx, &plan).unwrap().remove(0);
        assert_eq!(held.preserved, 0);
        assert!(!job.automated.contains_key("empty"));
        assert!(
            held.out
                .gaps
                .iter()
                .any(|s| s.contains("Review the original binding"))
        );
    }
}
