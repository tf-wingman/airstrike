//! A response can propose only the description records assigned to that turn.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Procedure, Suite};
use airstrike_discovery::redact;
use airstrike_harness::{Output, Stage};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};

use crate::inventory::digest;
use crate::linking::{chain, linked_id};
use crate::prompt::{Draft, Response, Task};
use crate::{Assignment, DESIGN_PATH, Design};

/// Keep invalid drafts in memory only for the correction turn. A gap stored
/// in the product repository contains the validation reason, never this draft.
#[derive(Serialize, Default)]
pub(crate) struct Correction {
    pub reason: String,
    record: String,
    links: Vec<crate::Link>,
}

pub(crate) struct Delivery {
    pub cases: BTreeMap<String, Case>,
    pub suites: BTreeMap<String, Suite>,
    pub index: Design,
    blocked: BTreeSet<String>,
    modified: BTreeSet<String>,
    journeys: BTreeMap<String, Procedure>,
    pub(crate) output: Output,
}

const FIXTURE_HINT: &str =
    "Use a disposable fixture profile name. Omit credentials and literal credential fields.";

pub(crate) fn public_record(record: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(record)?;
    ensure!(redact(&text) == text, FIXTURE_HINT);
    Ok(())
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
            public_record(s)?;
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
            journeys: BTreeMap::new(),
            output: Output::default(),
        })
    }

    fn draft(&mut self, job: &Assignment, draft: &Draft, tasks: &[Task]) -> Result<()> {
        let case = job.validate(&draft.record, &draft.links)?;
        public_record(&case)?;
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
            public_record(&suite)?;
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

    fn queue_journey(&mut self, record: &str, batch: &[Assignment]) -> Result<()> {
        let journey: Procedure = serde_json::from_str(record)?;
        public_record(&journey)?;
        ensure!(
            journey.steps.len() >= 2
                && journey.id == format!("journey-{}", journey.steps[0].case_id),
            "Use at least two steps and the assigned journey ID."
        );
        ensure!(
            journey.steps.iter().all(|s| batch
                .iter()
                .any(|a| a.id == s.case_id && a.revision == s.revision)),
            "Journey refers to an unassigned case or revision."
        );
        // A correction can replace the same path. Other variants or step
        // sequences can start at this case and must survive independently.
        self.journeys.insert(chain(&journey)?, journey);
        Ok(())
    }

    async fn procedure(&mut self, ctx: &Stage, mut journey: Procedure) -> Result<()> {
        let mut records = BTreeMap::new();
        for step in &journey.steps {
            ensure!(
                self.output
                    .files
                    .contains_key(&format!("cases/{}.json", step.case_id)),
                "Missing validated case {} revision {}.",
                step.case_id,
                step.revision
            );
            records.insert(&step.case_id, &self.cases[&step.case_id]);
        }
        let cases = records.into_values().cloned().collect::<Vec<_>>();
        if let Err(error) = journey.validate(&cases) {
            if ctx.remaining() == 0 {
                return Err(error);
            }
            crate::prompt::repair_journey(ctx, &mut journey, &cases, &format!("{error:#}")).await?;
        }
        self.save_procedure(ctx, journey)
    }

    /// Both the original assignment and the optional linking pass go through
    /// the same revision, ownership and removal checks.
    pub(crate) fn save_procedure(&mut self, ctx: &Stage, mut journey: Procedure) -> Result<()> {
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
        public_record(&journey)?;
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
        batch: &[Assignment],
        reply: Response,
    ) -> BTreeMap<String, Correction> {
        let mut errors = BTreeMap::new();
        for job in batch {
            let mut drafts = reply.drafts.iter().filter(|d| d.case_id == job.id);
            let Some(draft) = drafts.next().filter(|_| drafts.next().is_none()) else {
                errors.insert(
                    job.id.clone(),
                    Correction {
                        reason: "Provide exactly one draft.".into(),
                        ..Default::default()
                    },
                );
                continue;
            };
            if !draft.gap.trim().is_empty() {
                self.index.gaps.push(job.gap(&redact(&draft.gap)));
                continue;
            }
            if let Err(e) = self.draft(job, draft, &reply.suites) {
                let parsed = serde_json::from_str::<Case>(&draft.record).ok();
                if parsed.as_ref().is_some_and(|c| public_record(c).is_err())
                    || redact(&draft.record) != draft.record
                    || public_record(&draft.links).is_err()
                {
                    errors.insert(
                        job.id.clone(),
                        Correction {
                            reason: FIXTURE_HINT.into(),
                            ..Default::default()
                        },
                    );
                    continue;
                }
                let mut message = redact(&format!("{e:#}"));
                if let Some(c) = parsed
                    && c.method == "pairwise"
                    && let Ok(parameters) = serde_json::to_value(&c.parameters)
                    && let Ok(sample) =
                        airstrike_methods::pairwise_selection(&parameters, c.variants.len())
                {
                    message.push_str(&format!(" Feasible input suggestion at the same row count: {}. Derive each expectation separately.",sample["rows"]));
                }
                errors.insert(
                    job.id.clone(),
                    Correction {
                        reason: message,
                        record: draft.record.clone(),
                        links: draft.links.clone(),
                    },
                );
            }
        }
        for record in reply.procedures {
            if let Err(error) = self.queue_journey(&record, batch) {
                self.index
                    .gaps
                    .push(format!("Journey omitted for {}. {error:#}", batch[0].id));
            }
        }
        errors
    }

    pub async fn batch_procedures(&mut self, ctx: &Stage) -> Result<()> {
        // A referenced case may have needed a second turn. Resolve journeys
        // only against the final set of successfully validated assignments.
        let mut primary = BTreeMap::new();
        for (signature, mut journey) in std::mem::take(&mut self.journeys) {
            // Retain the original ID for its existing path. For a new family
            // the first signature in sorted order gets the short ID.
            let original = primary.entry(journey.id.clone()).or_insert_with(|| {
                ctx.json::<Procedure>(&format!("procedures/{}.json", journey.id))
                    .and_then(|saved| chain(&saved))
                    .unwrap_or_else(|_| signature.clone())
            });
            if *original != signature {
                journey.id = linked_id(&signature);
            }
            let id = journey.id.clone();
            if let Err(error) = self.procedure(ctx, journey).await {
                self.index
                    .gaps
                    .push(format!("Journey {id} omitted. {error:#}"));
            }
        }
        ensure!(!ctx.stopped(), "Description stage stopped.");
        Ok(())
    }

    pub fn finish(mut self, ctx: &Stage) -> Result<Output> {
        ensure!(!ctx.stopped(), "Description stage stopped.");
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
        for gap in &mut self.index.gaps {
            *gap = redact(gap);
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
        let procedures = self
            .output
            .files
            .keys()
            .filter(|p| p.starts_with("procedures/"))
            .count();
        self.output.message = format!(
            "Case families changed · {families}. Procedures changed · {procedures}. Design gaps · {}.",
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

    async fn finish(mut delivery: Delivery, ctx: &Stage) -> Output {
        delivery.batch_procedures(ctx).await.unwrap();
        delivery.finish(ctx).unwrap()
    }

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

    #[tokio::test]
    async fn preserve_valid_sibling_and_request_the_omitted_draft() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, reply) = answer();
        let mut omitted = job.clone();
        omitted.id = "missing".into();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let errors = delivery.receive(&[job, omitted], reply);
        assert_eq!(errors.len(), 1);
        assert!(errors.contains_key("missing"));
        let out = finish(delivery, &ctx).await;
        assert!(out.gaps.is_empty());
        assert!(out.files.contains_key("cases/rename.json"));
        assert!(out.files.contains_key("suites/files.json"));
        assert!(out.files.contains_key("procedures/journey-rename.json"));
        assert!(!out.files.contains_key("cases/missing.json"));
        assert!(out.message.contains("Procedures changed · 1"));
        assert_eq!(out.files.len(), 4);
    }

    #[tokio::test]
    async fn preserve_distinct_variant_paths_and_their_existing_ids() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, mut reply) = answer();
        let draft = &mut reply.drafts[0];
        let mut case: Case = serde_json::from_str(&draft.record).unwrap();
        let mut second = case.variants[0].clone();
        second.id = "guest".into();
        draft.links[0].variant_ids.push(second.id.clone());
        case.variants.push(second);
        draft.record = serde_json::to_string(&case).unwrap();
        let mut guest: Procedure = serde_json::from_str(&reply.procedures[0]).unwrap();
        for step in &mut guest.steps {
            step.variant_id = "guest".into();
        }
        reply
            .procedures
            .push(serde_json::to_string(&guest).unwrap());
        reply.procedures.push(reply.procedures[0].clone());

        let mut delivery = Delivery::open(&ctx).unwrap();
        assert!(
            delivery
                .receive(std::slice::from_ref(&job), reply)
                .is_empty()
        );
        let out = finish(delivery, &ctx).await;
        assert!(out.gaps.is_empty(), "{:?}", out.gaps);
        let mut ids = BTreeSet::new();
        let mut variants = BTreeSet::new();
        let mut alternate = None;
        for (path, text) in &out.files {
            let file = ctx.tests.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
            if path.starts_with("procedures/") {
                let path: Procedure = serde_json::from_str(text).unwrap();
                ids.insert(path.execution_case(std::slice::from_ref(&case)).unwrap().id);
                variants.insert(path.steps[0].variant_id.clone());
                if path.id != "journey-rename" {
                    alternate = Some(path);
                }
            }
        }
        assert_eq!(ids.len(), 2);
        assert_eq!(variants, BTreeSet::from(["viewer".into(), "guest".into()]));

        // A later response may contain only the second path. Its revision must
        // not take over the short ID or recreate the already saved procedure.
        let mut delivery = Delivery::open(&ctx).unwrap();
        let mut alternate = alternate.unwrap();
        alternate.id = "journey-rename".into();
        let mut reply = answer().1;
        reply.drafts[0].record = serde_json::to_string(&case).unwrap();
        reply.drafts[0].links[0].variant_ids.push("guest".into());
        reply.procedures = vec![serde_json::to_string(&alternate).unwrap()];
        assert!(delivery.receive(&[job], reply).is_empty());
        let out = finish(delivery, &ctx).await;
        assert!(out.gaps.is_empty(), "{:?}", out.gaps);
        assert!(!out.files.keys().any(|p| p.starts_with("procedures/")));
    }

    #[tokio::test]
    async fn resolve_a_journey_after_its_case_has_been_corrected() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, mut reply) = answer();
        reply.drafts[0].record = "bad JSON".into();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let jobs = [job];
        let errors = delivery.receive(&jobs, reply);
        assert_eq!(errors["rename"].record, "bad JSON");
        let (_, mut second) = answer();
        second.procedures.clear();
        assert!(delivery.receive(&jobs, second).is_empty());
        let out = finish(delivery, &ctx).await;
        assert!(out.gaps.is_empty(), "{:?}", out.gaps);
        assert!(out.files.contains_key("procedures/journey-rename.json"));
        assert!(!out.files[DESIGN_PATH].contains("bad JSON"));
    }

    #[tokio::test]
    async fn preserve_human_journey_and_unrelated_malformed_records() {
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
        assert!(delivery.receive(&[job], reply).is_empty());
        let out = finish(delivery, &ctx).await;
        assert!(out.files.contains_key("cases/rename.json"));
        assert!(!out.files.contains_key("procedures/journey-rename.json"));
        assert!(!out.files.contains_key("suites/other.json"));
        assert!(out.gaps.iter().any(|g| g.contains("Preserved user edits")));
        assert!(out.gaps.iter().any(|g| g.contains("suites/other.json")));
    }

    #[tokio::test]
    async fn complete_draft_survives_open_questions_but_cannot_be_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, mut reply) = answer();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let mut record: serde_json::Value = serde_json::from_str(&reply.drafts[0].record).unwrap();
        record["open_questions"] = json!(["Is localization required?"]);
        reply.drafts[0].record = record.to_string();
        assert!(
            delivery
                .receive(std::slice::from_ref(&job), reply)
                .is_empty()
        );
        let out = finish(delivery, &ctx).await;
        assert!(out.gaps[0].contains("Is localization required?"));
        let case = Case::parse(&out.files["cases/rename.json"]).unwrap();
        case.validate(airstrike_cases::Mode::Implement).unwrap();
        assert!(case.validate(airstrike_cases::Mode::Accept).is_err());
        let (_, _, link) = fixture();
        record["steps"][1]["checks"][0]
            .as_object_mut()
            .unwrap()
            .remove("expected");
        assert!(job.validate(&record.to_string(), &[link]).is_err());
    }

    #[tokio::test]
    async fn reject_literal_credentials_without_echoing_them_in_a_correction() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, mut reply) = answer();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let mut record: serde_json::Value = serde_json::from_str(&reply.drafts[0].record).unwrap();
        record["variants"][0]["inputs"]["password"] = json!("fixture-only-literal");
        reply.drafts[0].record = record.to_string();
        let jobs = [job];
        let problems = delivery.receive(&jobs, reply);
        assert_eq!(problems["rename"].reason, FIXTURE_HINT);
        assert!(
            !serde_json::to_string(&problems)
                .unwrap()
                .contains("fixture-only-literal")
        );
        let (_, mut safe) = answer();
        record["variants"][0]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("password");
        record["variants"][0]["inputs"]["credential_profile"] = json!("viewer");
        safe.drafts[0].record = record.to_string();
        assert!(delivery.receive(&jobs, safe).is_empty());
        let out = finish(delivery, &ctx).await;
        assert!(out.files["cases/rename.json"].contains("credential_profile"));
        assert!(
            out.files
                .values()
                .all(|s| !s.contains("fixture-only-literal"))
        );
    }

    #[tokio::test]
    async fn do_not_overwrite_malformed_case_at_an_assigned_path() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = stage(temp.path());
        let (job, reply) = answer();
        fs::create_dir(ctx.tests.join("cases")).unwrap();
        fs::write(ctx.tests.join("cases/rename.json"), "unfinished").unwrap();
        let mut delivery = Delivery::open(&ctx).unwrap();
        let errors = delivery.receive(&[job], reply);
        assert!(errors["rename"].reason.contains("needs repair"));
        let out = finish(delivery, &ctx).await;
        assert_eq!(out.files.len(), 1);
        assert!(out.files.contains_key(DESIGN_PATH));
    }
}
