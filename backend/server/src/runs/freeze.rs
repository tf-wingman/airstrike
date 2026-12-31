//! The user or schedule selects IDs. Everything that grants access comes from
//! the project's settings and operator configuration, never the test repository.

use super::{Selection, package};
use crate::{App, Error, Project, Result, assets, projects::Input};
use airstrike_design::{DESIGN_PATH, Design};
use airstrike_discovery::{ExecutionScope, Options};
use airstrike_executor::{Campaign, Limits, Target, Workspace};
use airstrike_planner::{Plan, SCOPE_PATH, inputs_digest};
use airstrike_remote::AuthorizedRemote;
use airstrike_repo::Repo;
use airstrike_report::{DEFAULT_TEMPLATE, ReportMeta, RequiredLink, TEMPLATE_PATH, Template};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::Permissions,
    os::unix::fs::PermissionsExt,
    path::Path,
};
use tempfile::TempDir;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub(super) struct Frozen {
    pub campaign: Campaign,
    pub meta: ReportMeta,
    pub template: Template,
    // Recovery can find a completed checkpoint before the first report exists.
    #[serde(default)]
    pub parser_revision: Option<String>,
    // A suite or fixture edit can change the design without changing a case number.
    #[serde(default)]
    design_digests: BTreeMap<String, String>,
    #[serde(default)]
    inputs: Vec<Input>,
    version: String,
    package_sha256: Option<String>,
    routes: BTreeMap<String, AuthorizedRemote>,
    include: Vec<String>,
    exclude: Vec<String>,
    inspect_tests: bool,
}

fn routes(app: &App, targets: &[Target]) -> BTreeMap<String, AuthorizedRemote> {
    targets
        .iter()
        .filter(|target| !target.runners.is_empty())
        .filter_map(|t| {
            app.remote
                .get(&t.id)
                .map(|route| (t.id.clone(), route.clone()))
        })
        .collect()
}

fn manual_only(targets: &[Target]) -> bool {
    targets.iter().all(|target| target.runners.is_empty())
}

fn limits(project: &Project) -> Limits {
    let b = &project.settings.budget;
    Limits {
        parallel: b.parallel,
        timeout_secs: b.timeout_secs,
        runner_secs: b.runner_secs,
        max_bytes: b.max_bytes,
    }
}

/// A current passing case cannot prove an earlier requirement after a required
/// variant, expectation or check changed. Preserve the original links or a gap.
fn freeze_links(
    plan: &Plan,
    design: Option<&Design>,
    campaign: &Campaign,
    inputs: Option<&str>,
    meta: &mut ReportMeta,
) {
    let mut required: BTreeSet<_> = plan.required_obligations.iter().cloned().collect();
    let mut selection_notes = BTreeSet::new();
    for row in &plan.obligations {
        if row.required {
            required.insert(row.id.clone());
        }
        if !row.selected || row.decision != "include" {
            selection_notes.extend(row.selection_gap());
            let mut reason = format!("{} ({}). {}", row.operation_id, row.decision, row.reason);
            if !row.selection_reason.is_empty()
                && row.selection_reason != format!("{} — {}", row.decision, row.reason)
            {
                reason.push(' ');
                reason.push_str(&row.selection_reason);
            }
            if row.required || required.contains(&row.id) {
                meta.plan_gaps.insert(row.id.clone(), reason);
            } else {
                meta.omissions.push(format!("{} · {reason}", row.id));
            }
        }
    }
    meta.omissions.extend(
        plan.gaps
            .iter()
            .filter(|g| !selection_notes.contains(*g))
            .cloned(),
    );
    meta.required_obligations = required.iter().cloned().collect();
    let changed = if plan.source_revision != campaign.source_revision {
        Some(format!(
            "The scope plan was prepared for source {}. Confirm that it covers this build.",
            plan.source_revision
        ))
    } else if plan.inputs_sha256.as_deref() != inputs {
        Some("The declared product inputs differ from the scope plan. Review the current deployment and refresh scope.".into())
    } else {
        None
    };
    if let Some(reason) = changed {
        meta.omissions.push(reason.clone());
        for id in required {
            // Preserve the specific reason for any existing omission. The
            // changed inputs already appear once for the entire campaign.
            meta.plan_gaps.entry(id).or_insert_with(|| reason.clone());
        }
        return;
    }
    let Some(design) = design else { return };
    meta.omissions.extend(design.gaps.iter().cloned());
    for case in &campaign.cases {
        if !case.obligation_ids.iter().any(|id| required.contains(id)) {
            continue;
        }
        match design.verified_links(case, plan) {
            Ok(links) => {
                for link in links.iter().filter(|l| required.contains(&l.obligation_id)) {
                    let id = link.obligation_id.clone();
                    let frozen = RequiredLink {
                        case_id: case.id.clone(),
                        revision: case.revision,
                        variant_ids: link.variant_ids.clone(),
                        check_ids: link.check_ids.clone(),
                    };
                    if meta.required_links.insert(id.clone(), frozen).is_some() {
                        meta.plan_gaps.insert(
                            id,
                            "Multiple active design links claim this requirement.".into(),
                        );
                    }
                }
            }
            Err(error) => meta.omissions.push(format!(
                "{} r{} has no verified link. {error}",
                case.id, case.revision
            )),
        }
    }
}

/// Preserve all required obligations, including requirements that were too
/// expensive or had no case. Never infer scope from selected tests alone.
fn plan_and_layout(
    repo: &Repo,
    files: &[String],
    campaign: &Campaign,
    inputs: &[Input],
    meta: &mut ReportMeta,
) -> anyhow::Result<Template> {
    let revision = &campaign.test_revision;
    let digest = inputs_digest(&serde_json::to_value(inputs)?);
    if let Some(key) = &digest {
        meta.scope
            .push_str(&format!(" · Declared inputs SHA-256 {key}"));
        for input in inputs {
            meta.scope.push_str(&format!(
                " · {} {} ({})",
                input.kind, input.location, input.description
            ));
        }
    }
    if files.iter().any(|p| p == SCOPE_PATH) {
        let plan: Plan = serde_json::from_slice(&repo.read(revision, SCOPE_PATH)?)
            .context("Invalid scope plan.")?;
        ensure!(plan.schema_version == 1, "Unsupported scope plan version.");
        let design = if files.iter().any(|p| p == DESIGN_PATH) {
            match serde_json::from_slice::<Design>(&repo.read(revision, DESIGN_PATH)?) {
                Ok(design) => Some(design),
                Err(_) => {
                    meta.omissions
                        .push("Invalid design index. No requirement links were verified.".into());
                    None
                }
            }
        } else {
            None
        };
        freeze_links(&plan, design.as_ref(), campaign, digest.as_deref(), meta);
    } else {
        meta.omissions
            .push("No scope plan is available. Release coverage is unknown.".into());
    }
    if files.iter().any(|p| p == TEMPLATE_PATH) {
        let content = repo.read(revision, TEMPLATE_PATH)?;
        Template::parse(std::str::from_utf8(&content)?)
    } else {
        meta.omissions
            .push("No product report template. Used the built-in layout.".into());
        Template::parse(DEFAULT_TEMPLATE)
    }
}

/// Verify design links against the author's exact case first. Resolve rule
/// values only on the selected copies that the executor and reporter share.
fn resolve_rules(repo: &Repo, campaign: &mut Campaign, meta: &mut ReportMeta) {
    let selected: BTreeSet<_> = campaign.selected.iter().map(|s| &s.case_id).collect();
    let revision = &campaign.test_revision;
    for case in &mut campaign.cases {
        if case.rules.is_empty() || !selected.contains(&case.id) {
            continue;
        }
        match case.with_rule_values(|path| Ok(serde_json::from_slice(&repo.read(revision, path)?)?))
        {
            Ok(resolved) => *case = resolved,
            Err(error) => {
                // The executor marks symbolic expectations as unverified. Keep
                // independent observations and expose the unresolved coverage.
                let reason = format!(
                    "{} r{} has an unresolved rule. {error}",
                    case.id, case.revision
                );
                meta.omissions.push(reason.clone());
                for id in &case.obligation_ids {
                    if meta.required_obligations.contains(id) {
                        meta.plan_gaps
                            .entry(id.clone())
                            .or_insert_with(|| reason.clone());
                    }
                }
            }
        }
    }
}

impl Frozen {
    /// Resolve a manual start against the displayed test revision. A schedule
    /// uses the current HEAD, retaining any deleted selections as blocked work.
    pub(super) async fn capture(
        app: &App,
        project: &Project,
        id: Uuid,
        selection: &Selection,
        base: Option<&str>,
        trigger: String,
    ) -> Result<Self> {
        let settings = &project.settings;
        let targets =
            selection.authorize(&app.targets, &settings.targets, settings.budget.max_cases)?;
        let mut tree = assets::tree(app, project.id, None).await?;
        tree.cases.append(&mut tree.journeys);
        tree.journey_sources
            .retain(|id, _| selection.selected.iter().any(|s| &s.case_id == id));
        if let Some(base) = base {
            if base != tree.revision {
                return Err(Error::conflict(
                    "Test assets changed. Reload before starting a run.",
                ));
            }
            selection.check_variants(&tree.cases)?;
        }
        let package = app.package(project).filter(|_| !manual_only(&targets));
        let repo = project.repo.clone();
        let theme = app.profile().await?.theme;
        let mut frozen = Self {
            routes: routes(app, &targets),
            design_digests: tree.design_digests,
            inputs: settings.inputs.clone(),
            campaign: Campaign {
                run_id: id.to_string(),
                test_revision: tree.revision,
                source_revision: String::new(),
                cases: tree.cases,
                bindings: tree.bindings,
                profiles: tree.profiles,
                selected: selection.selected.clone(),
                targets,
                limits: limits(project),
            },
            meta: ReportMeta {
                product: settings.name.clone(),
                trigger,
                theme,
                accepted: tree.accepted,
                journey_sources: tree.journey_sources,
                scope: format!(
                    "{} · AirStrike {}",
                    selection.purpose,
                    env!("CARGO_PKG_VERSION")
                ),
                omissions: tree.issues,
                ..Default::default()
            },
            template: Template::parse(DEFAULT_TEMPLATE)?,
            parser_revision: Some(airstrike_executor::PARSER_REVISION.into()),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            package_sha256: None,
            include: settings.include.clone(),
            exclude: settings.exclude.clone(),
            inspect_tests: settings.inspect_tests,
        };
        tokio::task::spawn_blocking(move || -> Result<Self> {
            frozen.campaign.source_revision = repo.source_head()?.unwrap_or_default();
            if let Some(root) = package {
                let digest = package::fingerprint(&root)?;
                frozen
                    .meta
                    .scope
                    .push_str(&format!(" · Package SHA-256 {digest}"));
                frozen.package_sha256 = Some(digest);
            }
            frozen.template = plan_and_layout(
                &repo,
                &tree.files,
                &frozen.campaign,
                &frozen.inputs,
                &mut frozen.meta,
            )?;
            resolve_rules(&repo, &mut frozen.campaign, &mut frozen.meta);
            Ok(frozen)
        })
        .await?
    }

    /// Do not route a retry to a different build, alias, or broader permission
    /// set. Revocation applies even to a previously authorized snapshot.
    pub(super) fn authorize(
        &self,
        app: &App,
        project: &Project,
        selection: &Selection,
    ) -> Result<()> {
        let settings = &project.settings;
        let targets =
            selection.authorize(&app.targets, &settings.targets, settings.budget.max_cases)?;
        if !self.same_inputs(app, project, &targets)
            || self.campaign.limits != limits(project)
            || self.version != env!("CARGO_PKG_VERSION")
        {
            return Err(Error::conflict(
                "The target, scope or execution configuration changed. Start a new run.",
            ));
        }
        Ok(())
    }

    fn same_inputs(&self, app: &App, project: &Project, targets: &[Target]) -> bool {
        let settings = &project.settings;
        self.campaign.targets == targets
            && self.routes == routes(app, targets)
            && self.include == settings.include
            && self.inputs == settings.inputs
            && self.exclude == settings.exclude
            && self.inspect_tests == settings.inspect_tests
            && self.package_sha256.is_some()
                == (!manual_only(targets) && app.package(project).is_some())
    }

    /// Keep the original scope, test code and bindings. Only the acceptance
    /// ledger can supply new decisions for the exact historical design.
    pub(super) async fn review_meta(
        &self,
        app: &App,
        project: &Project,
        selection: &Selection,
    ) -> Result<ReportMeta> {
        selection.validate()?;
        let targets = selection.authorized_targets(&app.targets, &project.settings.targets)?;
        if !self.same_inputs(app, project, &targets) {
            return Err(Error::conflict(
                "The target or product scope differs from the saved run.",
            ));
        }
        let campaign = &self.campaign;
        let tree = assets::tree(app, project.id, Some(&campaign.test_revision)).await?;
        if tree.bindings_unavailable
            || tree.design_digests != self.design_digests
            || tree.bindings != campaign.bindings
            || tree.profiles != campaign.profiles
        {
            return Err(Error::conflict(
                "Cannot verify the original designs, bindings or runner profiles.",
            ));
        }
        let repo = project.repo.clone();
        let package = app
            .package(project)
            .filter(|_| !manual_only(&campaign.targets));
        let (source, digest) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            Ok((
                repo.source_head()?.unwrap_or_default(),
                package.as_deref().map(package::fingerprint).transpose()?,
            ))
        })
        .await??;
        if source != campaign.source_revision
            || digest != self.package_sha256
            || campaign.targets.iter().any(|t| t.build.trim().is_empty())
        {
            return Err(Error::conflict(
                "The current build does not match the recorded source, package or target.",
            ));
        }
        let mut meta = self.meta.clone();
        meta.accepted = tree.accepted;
        Ok(meta)
    }

    /// This method runs on a blocking thread. Keep the guard until all workers
    /// have exited. Only materialized, read-only inputs reach a target worker.
    pub(super) fn workspace(
        &self,
        repo: &Repo,
        scratch: &Path,
        package: Option<&Path>,
    ) -> anyhow::Result<(TempDir, Workspace)> {
        let guard = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(scratch)?;
        let tests = guard.path().join("tests");
        let campaign = &self.campaign;
        let output = repo.output_dir(&campaign.run_id)?;
        if manual_only(&campaign.targets) {
            // Manual targets need a checkpoint and a log, no executable inputs.
            std::fs::create_dir(&tests)?;
            return Ok((guard, Workspace::new(tests, None, output)));
        }
        // Workers need executable code and fixtures. Keep planning records,
        // credentials and reviewer context outside their mount namespace.
        repo.materialize_if(&campaign.test_revision, &tests, |path| {
            matches!(
                path.split('/').next(),
                Some("tests" | "scripts" | "fixtures")
            ) && !airstrike_discovery::credential_path(path)
        })?;
        let mut workspace = Workspace::new(tests, None, output);
        if !campaign.source_revision.is_empty() {
            let source = guard.path().join("source");
            let scope = ExecutionScope::new(&Options {
                blind: !self.inspect_tests,
                include: self.include.clone(),
                exclude: self.exclude.clone(),
                ..Default::default()
            })?;
            repo.materialize_source_if(&campaign.source_revision, &source, |name| {
                scope.permits(name)
            })?;
            super::cargo_lock::prepare(campaign, &workspace.tests, &source)?;
            workspace.source = Some(source);
        }
        if let Some(expected) = &self.package_sha256 {
            let product = guard.path().join("product");
            package::snapshot(
                package.context("Build no longer available.")?,
                &product,
                expected,
            )?;
            workspace.product_dir = Some(product);
        }
        workspace.remote = self.routes.clone();
        Ok((guard, workspace))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_repo::Change;
    use serde_json::json;

    #[test]
    fn a_later_plan_or_test_edit_cannot_change_the_captured_assignment() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let app = root.join("app");
        std::fs::create_dir(&app)?;
        let input = Repo::open(&app, None, &root.join("input"))?;
        let source_revision = input.commit(
            &input.init()?,
            "Developer",
            "Add source",
            &[
                Change::write("scripts/start.py", "source"),
                Change::write("tests/test_old.py", "existing suite"),
                Change::write("docs/restricted.md", "excluded"),
            ],
        )?;
        let repo = Repo::open(&app, Some(input.tests()), &root.join("tests"))?;
        let plan = json!({
            "schema_version":1, "source_revision":source_revision, "test_revision":"base", "catalog_version":1,
            "budget":{"max_cases":1,"runner_secs":5,"estimated_secs":6,"unpriced":0},
            "obligations":[], "selected":[], "required_obligations":["omitted"], "gaps":["budget"]
        });
        let revision = repo.commit(
            &repo.init()?,
            "Author",
            "Add assets",
            &[
                Change::write(SCOPE_PATH, plan.to_string()),
                Change::write(TEMPLATE_PATH, r#"{"schema_version":1,"revision":2}"#),
                Change::write("tests/test_run.py", "pinned"),
                Change::write("fixtures/credentials.json", "private"),
                Change::write("analysis/review.md", "private"),
            ],
        )?;
        let files = repo.list(&revision, "")?;
        repo.commit(
            &revision,
            "Author",
            "Update assets",
            &[
                Change::write("tests/test_run.py", "new"),
                Change::write(TEMPLATE_PATH, DEFAULT_TEMPLATE),
                Change::delete(SCOPE_PATH),
            ],
        )?;
        let campaign = Campaign {
            run_id: Uuid::now_v7().to_string(),
            source_revision,
            test_revision: revision,
            cases: vec![],
            profiles: vec![],
            bindings: vec![],
            selected: vec![],
            targets: vec![Target::local("one")],
            limits: Limits::default(),
        };
        let mut meta = ReportMeta::default();
        let template = plan_and_layout(&repo, &files, &campaign, &[], &mut meta)?;
        assert_eq!(template.revision, 2);
        assert_eq!(meta.required_obligations, ["omitted"]);
        assert_eq!(meta.omissions, ["budget"]);
        let frozen = Frozen {
            campaign,
            meta,
            template,
            parser_revision: Some(airstrike_executor::PARSER_REVISION.into()),
            design_digests: BTreeMap::from([("read".into(), "digest".into())]),
            inputs: vec![],
            include: vec![],
            exclude: vec!["docs".into()],
            inspect_tests: false,
            routes: BTreeMap::new(),
            package_sha256: None,
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let mut serialized = serde_json::to_value(&frozen)?;
        assert_eq!(serialized["design_digests"]["read"], "digest");
        assert_eq!(
            serialized["parser_revision"],
            airstrike_executor::PARSER_REVISION
        );
        serialized.as_object_mut().unwrap().remove("design_digests");
        serialized
            .as_object_mut()
            .unwrap()
            .remove("parser_revision");
        let legacy: Frozen = serde_json::from_value(serialized)?;
        assert!(legacy.design_digests.is_empty());
        assert!(legacy.parser_revision.is_none());
        let (guard, workspace) = frozen.workspace(&repo, root, None)?;
        assert_eq!(
            std::fs::read_to_string(workspace.tests.join("tests/test_run.py"))?,
            "pinned"
        );
        assert!(!workspace.tests.join("fixtures/credentials.json").exists());
        assert!(!workspace.tests.join("analysis/review.md").exists());
        let source = workspace.source.unwrap();
        assert!(source.join("scripts/start.py").exists());
        assert!(!source.join("tests/test_old.py").exists());
        assert!(!source.join("docs/restricted.md").exists());
        drop(guard);
        assert!(!source.exists());
        assert!(workspace.output.exists());
        Ok(())
    }

    #[test]
    fn distinguish_each_omission_from_unrelated_notes_and_changed_inputs() {
        use airstrike_planner::{Obligation, select};
        let rows =
            [("write", true), ("list", false), ("read", false)].map(|(op, required)| Obligation {
                operation_id: op.into(),
                reason: format!("Missing {op} contract."),
                decision: if op == "read" {
                    "include"
                } else {
                    "needs_decision"
                }
                .into(),
                required,
                ..Default::default()
            });
        let required = rows[0].identity();
        let plan = select(
            "source",
            "assets",
            4,
            10,
            rows.into(),
            vec!["Independent note".into()],
        );
        let campaign = Campaign {
            run_id: "test".into(),
            source_revision: "changed".into(),
            test_revision: "assets".into(),
            cases: vec![],
            bindings: vec![],
            profiles: vec![],
            selected: vec![],
            targets: vec![],
            limits: Limits::default(),
        };
        let mut meta = ReportMeta::default();
        freeze_links(&plan, None, &campaign, None, &mut meta);
        assert_eq!(meta.required_obligations, std::slice::from_ref(&required));
        assert_eq!(
            meta.plan_gaps[&required],
            "write (needs_decision). Missing write contract."
        );
        let notes = meta.omissions.join("\n");
        assert!(!notes.contains("Missing write contract."));
        assert_eq!(notes.matches("Missing list contract.").count(), 1);
        assert_eq!(notes.matches("Missing read contract.").count(), 1);
        assert!(notes.contains("No recognized implementation"));
        assert!(notes.contains("Independent note"));
        assert!(notes.contains("prepared for source"));
    }

    #[test]
    fn missing_variant_or_changed_plan_never_inherits_release_credit() -> anyhow::Result<()> {
        use airstrike_design::{Assignment, Link};
        use airstrike_planner::Obligation;
        let case: airstrike_cases::Case =
            serde_json::from_str(include_str!("../../../cases/src/rename.json"))?;
        let id = case.obligation_ids[0].clone();
        let obligation = Obligation {
            id: id.clone(),
            method: case.method.clone(),
            implementation: case.implementation.clone(),
            required: true,
            selected: true,
            decision: "include".into(),
            ..Default::default()
        };
        let mut plan: Plan = serde_json::from_value(json!({
            "schema_version":1,"source_revision":"source","test_revision":"base","catalog_version":1,
            "budget":{"max_cases":1,"runner_secs":5,"estimated_secs":1,"unpriced":0},
            "obligations":[obligation],"selected":[id],"required_obligations":[id],"gaps":[]
        }))?;
        let work = Assignment {
            id: case.id.clone(),
            suite_id: case.suite_id.clone(),
            revision: case.revision,
            obligations: vec![obligation],
        };
        let mut design = Design::new("source".into());
        design.record(
            &work,
            &case,
            vec![Link {
                obligation_id: id.clone(),
                variant_ids: vec!["editor".into(), "viewer".into()],
                check_ids: vec!["saved".into()],
            }],
        )?;
        let mut campaign = Campaign {
            run_id: "test".into(),
            source_revision: "source".into(),
            test_revision: "assets".into(),
            cases: vec![case],
            bindings: vec![],
            profiles: vec![],
            selected: vec![],
            targets: vec![],
            limits: Limits::default(),
        };
        let links = |plan: &Plan, campaign: &Campaign| {
            let mut meta = ReportMeta::default();
            freeze_links(plan, Some(&design), campaign, None, &mut meta);
            meta
        };
        let original = links(&plan, &campaign);
        assert_eq!(
            original.required_links[&id].variant_ids,
            ["editor", "viewer"]
        );
        campaign.source_revision = "new".into();
        assert!(links(&plan, &campaign).plan_gaps.contains_key(&id));
        campaign.source_revision = "source".into();
        let mut different = ReportMeta::default();
        freeze_links(
            &plan,
            Some(&design),
            &campaign,
            Some("build-b"),
            &mut different,
        );
        assert!(different.required_links.is_empty());
        assert!(different.plan_gaps[&id].contains("product inputs"));
        plan.inputs_sha256 = Some("build-b".into());
        assert!(links(&plan, &campaign).plan_gaps.contains_key(&id));
        let mut same = ReportMeta::default();
        freeze_links(&plan, Some(&design), &campaign, Some("build-b"), &mut same);
        assert!(same.required_links.contains_key(&id));
        plan.inputs_sha256 = None;
        campaign.cases[0].variants.pop();
        assert!(links(&plan, &campaign).required_links.is_empty());
        plan.obligations[0].decision = "needs_decision".into();
        assert!(links(&plan, &campaign).plan_gaps.contains_key(&id));
        Ok(())
    }
}
