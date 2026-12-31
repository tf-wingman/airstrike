//! A response can propose only the description records assigned to that turn.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Procedure, Suite};
use airstrike_harness::{Output, Stage};
use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;

use crate::inventory::digest;
use crate::prompt::{Draft, Response, Task};
use crate::{Assignment, DESIGN_PATH, Design};

pub(crate) struct Delivery {
    pub cases: BTreeMap<String, Case>,
    pub suites: BTreeMap<String, Suite>,
    pub index: Design,
    blocked: BTreeSet<String>,
    modified: BTreeSet<String>,
    output: Output,
}

fn load<T: DeserializeOwned>(
    ctx: &Stage,
    dir: &str,
    blocked: &mut BTreeSet<String>,
    identify: impl Fn(&T) -> Result<String>,
) -> Result<BTreeMap<String, T>> {
    let mut records = BTreeMap::new();
    for path in ctx.list(dir)?.into_iter().filter(|p| p.ends_with(".json")) {
        let record = ctx.json::<T>(&path).and_then(|item| {
            let id = identify(&item)?;
            ensure!(path == format!("{dir}/{id}.json"), "Wrong asset path");
            Ok((id, item))
        });
        match record {
            Ok((id, item)) => {
                records.insert(id, item);
            }
            Err(_) => {
                blocked.insert(path);
            }
        }
    }
    Ok(records)
}

impl Delivery {
    pub fn open(ctx: &Stage) -> Result<Self> {
        let mut blocked = BTreeSet::new();
        let cases = load(ctx, "cases", &mut blocked, |c: &Case| {
            c.validate(airstrike_cases::Mode::Draft)?;
            Ok(c.id.clone())
        })?;
        let suites = load(ctx, "suites", &mut blocked, |s: &Suite| {
            s.validate()?;
            ensure!(
                s.case_ids.iter().all(|id| cases.contains_key(id)),
                "Suite references an unavailable case."
            );
            Ok(s.id.clone())
        })?;
        let index = if ctx.list("inventories")?.iter().any(|p| p == DESIGN_PATH) {
            ctx.json(DESIGN_PATH)?
        } else {
            Design::new(ctx.project.source_revision.clone())
        };
        Ok(Self {
            cases,
            suites,
            index,
            blocked,
            modified: BTreeSet::new(),
            output: Output::default(),
        })
    }

    fn draft(&mut self, job: &Assignment, draft: &Draft, tasks: &[Task]) -> Result<()> {
        let case = job.validate(&draft.record, &draft.links)?;
        let path = format!("cases/{}.json", case.id);
        ensure!(
            !self.blocked.contains(&path)
                && !self
                    .blocked
                    .contains(&format!("suites/{}.json", case.suite_id)),
            "An existing asset needs repair before a new version can be written."
        );
        if !self.suites.contains_key(&case.suite_id) {
            let task = tasks
                .iter()
                .find(|t| t.suite_id == case.suite_id)
                .context("Describe the new suite.")?;
            let suite = Suite {
                schema_version: 1,
                id: case.suite_id.clone(),
                revision: 1,
                title: job.obligations[0].suite.clone(),
                purpose: task.purpose.clone(),
                boundary: task.boundary.clone(),
                setup: task.setup.clone(),
                case_ids: vec![],
            };
            suite.validate()?;
            self.modified.insert(suite.id.clone());
            self.suites.insert(suite.id.clone(), suite);
        }
        let suite = self.suites.get_mut(&case.suite_id).unwrap();
        if !suite.case_ids.contains(&case.id) {
            if !self.modified.contains(&suite.id) {
                suite.revision = suite
                    .revision
                    .checked_add(1)
                    .context("Suite revision overflow.")?;
                self.modified.insert(suite.id.clone());
            }
            suite.case_ids.push(case.id.clone());
        }
        self.index.record(job, &case, draft.links.clone())?;
        self.output.put_json(path, &case)?;
        self.cases.insert(case.id.clone(), case);
        Ok(())
    }

    fn procedure(&mut self, ctx: &Stage, record: &str, batch: &[Case]) -> Result<()> {
        let mut journey: Procedure = serde_json::from_str(record)?;
        journey.validate(batch)?;
        ensure!(
            journey.steps.len() >= 2
                && journey.id == format!("journey-{}", journey.steps[0].case_id),
            "Use at least two steps and the assigned journey ID."
        );
        let path = format!("procedures/{}.json", journey.id);
        journey.revision = 1;
        if ctx.list("procedures")?.contains(&path) {
            let previous: Procedure = ctx.json(&path)?;
            ensure!(
                self.index.procedures.get(&journey.id) == Some(&digest(&previous)?),
                "Preserved user edits in {path}."
            );
            journey.revision = previous.revision;
            if journey == previous {
                return Ok(());
            }
            journey.revision = previous
                .revision
                .checked_add(1)
                .context("Journey revision overflow.")?;
        } else {
            ensure!(
                !self.index.procedures.contains_key(&journey.id),
                "Preserved removal of {path}."
            );
        }
        self.output.put_json(path, &journey)?;
        self.index
            .procedures
            .insert(journey.id.clone(), digest(&journey)?);
        Ok(())
    }

    /// Keep valid families even when another draft needs correction. A genuine
    /// unanswered question is a gap, not a request to guess an expected value.
    pub fn receive(
        &mut self,
        ctx: &Stage,
        batch: &[Assignment],
        reply: Response,
    ) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        let mut saved = vec![];
        for job in batch {
            let mut drafts = reply.drafts.iter().filter(|d| d.case_id == job.id);
            let Some(draft) = drafts.next().filter(|_| drafts.next().is_none()) else {
                errors.insert(job.id.clone(), "Provide exactly one draft.".into());
                continue;
            };
            if !draft.gap.trim().is_empty() {
                self.index.gaps.push(job.gap(&draft.gap));
                continue;
            }
            match self.draft(job, draft, &reply.suites) {
                Ok(()) => saved.push(self.cases[&job.id].clone()),
                Err(e) => {
                    let mut message = format!("{e:#}");
                    if let Ok(c) = Case::parse(&draft.record)
                        && c.method == "pairwise"
                        && let Ok(parameters) = serde_json::to_value(&c.parameters)
                        && let Ok(sample) =
                            airstrike_methods::pairwise_selection(&parameters, c.variants.len())
                    {
                        message.push_str(&format!(" Feasible input suggestion at the same row count: {}. Derive each expectation separately.",sample["rows"]));
                    }
                    errors.insert(job.id.clone(), message);
                }
            }
        }
        for record in reply.procedures {
            if let Err(error) = self.procedure(ctx, &record, &saved) {
                self.index
                    .gaps
                    .push(format!("Journey omitted for {}. {error:#}", batch[0].id));
            }
        }
        errors
    }

    pub fn finish(mut self, ctx: &Stage) -> Result<Output> {
        for path in self.blocked {
            self.index.gaps.push(format!(
                "Preserved invalid asset {path}. Review its structure."
            ));
        }
        let cases: Vec<_> = self.cases.into_values().collect();
        for id in self.modified {
            let suite = &self.suites[&id];
            suite.validate_cases(&cases)?;
            self.output.put_json(format!("suites/{id}.json"), suite)?;
        }
        self.index.gaps.sort();
        self.index.gaps.dedup();
        self.output.gaps.clone_from(&self.index.gaps);
        if ctx.json::<Design>(DESIGN_PATH).ok().as_ref() != Some(&self.index) {
            self.output.put_json(DESIGN_PATH, &self.index)?;
        }
        let families = self
            .output
            .files
            .keys()
            .filter(|p| p.starts_with("cases/"))
            .count();
        self.output.message = format!(
            "{families} new or revised case families. {} design gaps.",
            self.output.gaps.len()
        );
        Ok(self.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::tests::fixture;
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use serde_json::json;
    use std::fs;
    use tokio::sync::mpsc;

    fn stage(root: &std::path::Path) -> Stage {
        Stage::new(
            "describe",
            Project::default(),
            None,
            root.into(),
            String::new(),
            json!(null),
            Client::new(root),
            0,
            mpsc::unbounded_channel().0,
        )
    }

    fn answer() -> (Assignment, Response) {
        let (job, case, link) = fixture();
        let journey = json!({
            "schema_version":1,"id":"journey-rename","revision":1,"title":"Rename as viewer",
            "interface":"CLI","outcome":"Name unchanged","setup":"Disposable file",
            "cleanup":"Delete the file","steps":[
               {"case_id":"rename","revision":2,"variant_id":"viewer","step_id":"rename","before":"ready","after":"refused"},
               {"case_id":"rename","revision":2,"variant_id":"viewer","step_id":"read","before":"refused","after":"verified"}
            ]
        });
        let response = Response {
            drafts: vec![Draft {
                case_id: job.id.clone(),
                record: case.to_string(),
                links: vec![link],
                gap: String::new(),
            }],
            suites: vec![Task {
                suite_id: job.suite_id.clone(),
                purpose: "Protect file names".into(),
                setup: "File owned by another user".into(),
                boundary: "CLI".into(),
            }],
            procedures: vec![journey.to_string()],
        };
        let mut job = job;
        job.obligations[0].suite = "Files".into();
        (job, response)
    }

    #[test]
    fn preserve_valid_sibling_and_request_the_omitted_draft() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, reply) = answer();
        let mut omitted = job.clone();
        omitted.id = "missing".into();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let errors = delivery.receive(&ctx, &[job, omitted], reply);
        assert_eq!(errors.len(), 1);
        assert!(errors.contains_key("missing"));
        let out = delivery.finish(&ctx).unwrap();
        assert!(out.gaps.is_empty());
        assert!(out.files.contains_key("cases/rename.json"));
        assert!(out.files.contains_key("suites/files.json"));
        assert!(out.files.contains_key("procedures/journey-rename.json"));
        assert!(!out.files.contains_key("cases/missing.json"));
        assert_eq!(out.files.len(), 4);
    }

    #[test]
    fn preserve_human_journey_and_unrelated_malformed_records() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, reply) = answer();
        for dir in ["suites", "procedures"] {
            fs::create_dir(ctx.tests.join(dir)).unwrap();
        }
        fs::write(
            ctx.tests.join("procedures/journey-rename.json"),
            &reply.procedures[0],
        )
        .unwrap();
        fs::write(ctx.tests.join("suites/other.json"),r#"{"schema_version":1,"id":"other","revision":1,"title":"Other","purpose":"Own","boundary":"CLI","setup":"None","case_ids":["missing"]}"#).unwrap();
        let mut delivery = Delivery::open(&ctx).unwrap();
        assert!(delivery.receive(&ctx, &[job], reply).is_empty());
        let out = delivery.finish(&ctx).unwrap();
        assert!(out.files.contains_key("cases/rename.json"));
        assert!(!out.files.contains_key("procedures/journey-rename.json"));
        assert!(!out.files.contains_key("suites/other.json"));
        assert!(out.gaps.iter().any(|g| g.contains("Preserved user edits")));
        assert!(out.gaps.iter().any(|g| g.contains("suites/other.json")));
    }

    #[test]
    fn do_not_overwrite_malformed_case_at_an_assigned_path() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, reply) = answer();
        fs::create_dir(ctx.tests.join("cases")).unwrap();
        fs::write(ctx.tests.join("cases/rename.json"), "unfinished").unwrap();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let errors = delivery.receive(&ctx, &[job], reply);
        assert!(errors["rename"].contains("needs repair"));
        let out = delivery.finish(&ctx).unwrap();
        assert_eq!(out.files.len(), 1);
        assert!(out.files.contains_key(DESIGN_PATH));
    }
}
