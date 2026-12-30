use super::*;
use airstrike_sdk::{Light, MatrixCell, matrix_cells, preview_cells, verdict_light};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

mod named;

fn legend(page: &mut Sheet) {
    page.legend = vec![
        (Tone::Good, "✓ Pass  "),
        (Tone::Warn, "! Attention  "),
        (Tone::Fail, "× Fail  "),
        (Tone::Idle, "○ Not run  "),
        (Tone::Live, "▶ Running  "),
        (Tone::Muted, "– No result"),
    ];
}

fn cell_id(cell: &MatrixCell) -> String {
    digest(&(&cell.config, &cell.action))
}

fn cell_detail(cell: &MatrixCell, frozen: bool) -> String {
    let mut lines = vec![cell.row_label(), format!("Operation  {}", cell.action)];
    if frozen {
        lines.push(counts(&cell.counts));
        if cell.missing_results > 0 {
            lines.push(format!("{} missing results", cell.missing_results));
        }
        if cell.active && cell.light == Light::Red {
            lines.push("▶ Also running".into());
        }
    }
    lines.push(
        cell.dispositions
            .iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(" · "),
    );
    lines.push(format!(
        "\nExpected behaviors  {}\nTest cases  {}",
        join(&cell.behaviors, "None"),
        join(&cell.cases, "None")
    ));
    lines.extend(cell.reasons.iter().cloned());
    lines.join("\n")
}

fn when(config: &Labels) -> Filters {
    config
        .iter()
        .map(|(k, v)| (k.clone(), vec![v.clone()]))
        .collect()
}

impl Context<'_> {
    fn matrix_rows(&self, source: Matrix) -> Option<(&Plan, Vec<MatrixCell>)> {
        let plan = self.store.plan(source)?;
        let cells = match source {
            Matrix::Frozen(run) => matrix_cells(self.store.run(run)?),
            _ => preview_cells(plan),
        };
        Some((plan, cells))
    }

    fn matrix_header(&self, source: Matrix) -> Sheet {
        let label = match source {
            Matrix::Working => format!("Working r{}", self.detail.target.revision),
            Matrix::Preview => "Preview".to_owned(),
            Matrix::Frozen(run) => format!("Run {}", short(run)),
        };
        let mut page = Sheet::new(
            format!("Spec Matrices · {label}"),
            "",
            "No mappings available. Open Operations with A and Expected Behaviors with B.",
        );
        if let Some(slice) = self.store.plan(source).and_then(scope::label) {
            page.title.push_str(&format!(" · {slice}"));
        }
        legend(&mut page);
        if source == Matrix::Working {
            if let Some(latest) = self.store.history.rows.first() {
                page.action(
                    'M',
                    "Latest results",
                    Cmd::Go(Page::Matrix(Matrix::Frozen(latest.id))),
                );
            }
            inventory::rule_actions(&mut page);
        } else {
            page.action('w', "Working rules", Cmd::Go(Page::Matrix(Matrix::Working)));
            if let Matrix::Frozen(id) = source {
                page.action('p', "Frozen plan", Cmd::Go(Page::Plan(Some(id))));
                page.action('J', "Jobs", Cmd::Go(Page::Run(id)));
            }
        }
        page
    }

    pub fn matrix(&self, source: Matrix, configuration: Option<&str>) -> Sheet {
        let mut page = self.matrix_header(source);
        if source == Matrix::Working && configuration.is_none() {
            page.empty = "Press a to create a Spec Matrix. A, B and X manage shared operations, expected behaviors and parameters.".into();
            page.actions.insert(
                0,
                self.operator(Button::new(
                    'a',
                    "Add matrix",
                    Cmd::Design(crate::state::MatrixDraft::New),
                )),
            );
        }
        if configuration.is_none()
            && let Some(def) = self.spec_definition(source)
            && !def.matrices.is_empty()
        {
            return self.spec_list(page, source, def);
        }
        page.action('g', "Grid", Cmd::Go(Page::Grid(source)));
        let Some((plan, cells)) = self.matrix_rows(source) else {
            return page;
        };
        let frozen = matches!(source, Matrix::Frozen(_));
        let selected = plan
            .obligations
            .iter()
            .filter(|o| o.disposition == Disposition::Selected)
            .count();
        page.subtitle = format!(
            "{}{} of {} selected · {} · r{}",
            if plan.truncated {
                "Partial preview · "
            } else {
                ""
            },
            selected,
            quantity(plan.obligations.len(), "obligation"),
            quantity(cells.len(), "grouped cell"),
            plan.revision
        );
        for cell in cells {
            if configuration.is_some_and(|key| key != digest(&cell.config)) {
                continue;
            }
            let key = cell_id(&cell);
            let mut row = Row::new(&key, &cell.action, cell.row_label())
                .badge(
                    cell.light.into(),
                    run::judgment(cell.status_label(), cell.provisional),
                )
                .detail(cell_detail(&cell, frozen))
                .open("Assertions", Cmd::Go(Page::Cell(source, key)))
                .button(self.coordinator_draft(
                    'C',
                    "Ask Coordinator",
                    format!(
                        "Review {} for operation {} with {}. ",
                        page.title,
                        cell.action,
                        cell.row_label()
                    ),
                ));
            row.lights.push((cell.light, cell.active));
            if source == Matrix::Working {
                row = row.button(self.operator(Button::new(
                    'e',
                    "Edit operation",
                    Cmd::Edit(Section::Actions, cell.action.clone(), false),
                )));
            }
            page.push(row);
        }
        page
    }

    pub fn grid(&self, source: Matrix) -> Sheet {
        let mut page = self.matrix_header(source);
        page.action('g', "Cell list", Cmd::Go(Page::Matrix(source)));
        let Some((plan, cells)) = self.matrix_rows(source) else {
            return page;
        };
        let actions = cells
            .iter()
            .map(|c| c.action.as_str())
            .collect::<BTreeSet<_>>();
        let mut rows: BTreeMap<&Labels, BTreeMap<&str, &MatrixCell>> = BTreeMap::new();
        for cell in &cells {
            rows.entry(&cell.config)
                .or_default()
                .insert(&cell.action, cell);
        }
        let indexes = actions
            .iter()
            .enumerate()
            .map(|(i, a)| format!("{} {a}", i + 1))
            .collect::<Vec<_>>();
        page.subtitle = format!(
            "{}Columns  {}",
            if plan.truncated { "Partial · " } else { "" },
            indexes.join(" · ")
        );
        for (config, cells) in rows {
            let id = digest(config);
            let mut row = Row::new(&id, labels(config), "").open(
                "Operations",
                Cmd::Go(Page::Configuration(source, id.clone())),
            );
            if cells.values().any(|c| c.provisional) {
                row = row.badge(Tone::Accent, "Provisional AI");
            }
            let mut text = vec![labels(config), String::new()];
            for (i, key) in actions.iter().enumerate() {
                let cell = cells.get(key);
                let (symbol, active, status) = cell
                    .map_or((Light::Dash, false, "No mapping"), |c| {
                        (c.light, c.active, c.status_label())
                    });
                row.lights.push((symbol, active));
                text.push(format!(
                    "{:>2}. {}  {} · {}{}",
                    i + 1,
                    symbol.symbol(),
                    key,
                    run::judgment(status, cell.is_some_and(|c| c.provisional)),
                    if symbol == Light::Red && active {
                        " · ▶ Running"
                    } else {
                        ""
                    }
                ));
            }
            page.push(row.detail(text.join("\n")));
        }
        page
    }

    pub fn cell(&self, source: Matrix, key: &str) -> Sheet {
        let page = Sheet::new(
            "Selected obligations",
            "",
            "The selected cell is absent from this revision.",
        );
        let Some((plan, cells)) = self.matrix_rows(source) else {
            return page;
        };
        let Some(cell) = cells.iter().find(|c| cell_id(c) == key) else {
            return page;
        };
        self.checks(source, plan, cell, &cell.action)
    }

    fn checks(&self, source: Matrix, plan: &Plan, cell: &MatrixCell, label: &str) -> Sheet {
        let mut page = Sheet::new(
            format!("{} · {}", label, cell.row_label()),
            "",
            "The selected cell has no matching assertions.",
        );
        if matches!(source, Matrix::Frozen(_)) {
            legend(&mut page);
        }
        if let Some(slice) = scope::label(plan) {
            page.title.push_str(&format!(" · {slice}"));
        }
        page.subtitle = format!(
            "{} · {} · r{}",
            run::judgment(cell.status_label(), cell.provisional),
            quantity(cell.obligations.len(), "obligation"),
            plan.revision
        );
        let run = if let Matrix::Frozen(id) = source {
            self.store.run(id)
        } else {
            None
        };
        let def = &plan.definition;
        if source == Matrix::Working {
            let mut seed = Section::Behaviors.blank();
            seed["action"] = serde_json::json!(cell.action);
            seed["when"] = serde_json::json!(when(&cell.config));
            page.actions.push(self.operator(Button::new(
                'a',
                "Add expected behavior",
                Cmd::Add(Section::Behaviors, Some(seed)),
            )));
            // An empty behavior filter means all behaviors to the planner.
            if !cell.behaviors.is_empty() {
                self.launch_actions(
                    &mut page,
                    LaunchScope {
                        behaviors: cell.behaviors.clone(),
                        when: when(&cell.config),
                        ..LaunchScope::default()
                    },
                );
            }
        }
        let obligations = cell.obligations.iter().collect::<BTreeSet<_>>();
        let mut provisional = HashSet::new();
        let mut by_assignment: HashMap<&str, Vec<&CheckResult>> = HashMap::new();
        if let Some(run) = run {
            let mut planned = HashMap::new();
            for assignment in &plan.assignments {
                for check in &assignment.checks {
                    if obligations.contains(&check.obligation) {
                        planned.insert((&assignment.key, &check.key), &check.obligation);
                    }
                }
            }
            for check in &run.assessment.checks {
                let Some(&obligation) = planned.get(&(&check.assignment_key, &check.key)) else {
                    continue;
                };
                if check.provisional {
                    provisional.insert(obligation);
                }
                by_assignment
                    .entry(&check.assignment_key)
                    .or_default()
                    .push(check);
            }
        }
        for obligation in plan
            .obligations
            .iter()
            .filter(|o| obligations.contains(&o.key))
        {
            let behavior = def.behaviors.iter().find(|b| b.key == obligation.behavior);
            let assessment = run.and_then(|r| {
                r.assessment
                    .cells
                    .iter()
                    .find(|c| c.obligation == obligation.key)
            });
            let (tone, label) = if let Some(result) =
                assessment.filter(|_| obligation.disposition == Disposition::Selected)
            {
                let light = verdict_light(result.verdict);
                (
                    light.into(),
                    run::judgment(
                        format!("{} {}", light.symbol(), result.verdict),
                        provisional.contains(&obligation.key),
                    ),
                )
            } else {
                (Tone::Muted, format!("– {}", obligation.disposition))
            };
            let mut text = format!(
                "{}\n{}",
                obligation.display_reason(),
                assessment.map_or("", Cell::display_reason)
            );
            if let Some(b) = behavior {
                text.push_str(&format!(
                    "\n\nExpectation  {}\n{}\n\n{}",
                    b.expectation,
                    b.description,
                    json(b)
                ));
            }
            let mut row = Row::new(
                &obligation.key,
                if obligation.behavior.is_empty() {
                    "No expected behavior specified"
                } else {
                    &obligation.behavior
                },
                obligation.disposition.to_string(),
            )
            .badge(tone, label)
            .detail(text);
            if source == Matrix::Working && behavior.is_some() {
                row = row
                    .open(
                        "Test Cases",
                        Cmd::Go(Page::Detail(
                            Section::Behaviors,
                            obligation.behavior.clone(),
                        )),
                    )
                    .button(self.operator(Button::new(
                        'e',
                        "Edit expected behavior",
                        Cmd::Edit(Section::Behaviors, obligation.behavior.clone(), false),
                    )));
            } else {
                row = row.open("Inspect", Cmd::Inspect);
            }
            page.push(row);
        }
        if let Some(run) = run {
            let jobs = cell.jobs.iter().collect::<HashSet<_>>();
            let cases = plan
                .assignments
                .iter()
                .map(|a| (&a.key, a.case.as_str()))
                .collect::<HashMap<_, _>>();
            for job in run.jobs.iter().filter(|j| jobs.contains(&j.id)) {
                let case = cases
                    .get(&job.assignment_key)
                    .copied()
                    .unwrap_or(&job.assignment_key);
                let results = by_assignment
                    .get(job.assignment_key.as_str())
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let checks = results
                    .iter()
                    .map(|check| run::check_text(check))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                page.push(
                    Row::new(
                        job.id,
                        format!("Job · {case}"),
                        optional(&job.host, "Unplaced"),
                    )
                    .badge(
                        run::state_tone(job.status),
                        run::judgment(job.status, results.iter().any(|c| c.provisional)),
                    )
                    .detail(format!("{}\n\n{}\n\n{checks}", job.id, job.reason))
                    .open("Attempts", Cmd::Go(Page::Job(run.id, job.id)))
                    .action(
                        'l',
                        "Job logs",
                        run::logs(run.id, Some(job.id), None),
                    ),
                );
            }
        }
        for case in def.cases.iter().filter(|c| cell.cases.contains(&c.key)) {
            let mut row = Row::new(
                format!("case-{}", case.key),
                format!("Test case · {}", case.key),
                &case.name,
            )
            .detail(json(case));
            if self
                .detail
                .definition
                .cases
                .iter()
                .any(|c| c.key == case.key)
            {
                row = row.open(
                    "Working test case",
                    Cmd::Go(Page::Detail(Section::Cases, case.key.clone())),
                );
            }
            page.push(row);
        }
        page
    }

    pub fn plan(&self, frozen: Option<Uuid>) -> Sheet {
        let mut page = Sheet::new(
            if frozen.is_some() {
                "Frozen plan"
            } else {
                "Start run · preview"
            },
            "",
            "Waiting for the planner…",
        );
        let source = frozen.map_or(Matrix::Preview, Matrix::Frozen);
        let Some(plan) = self.store.plan(source) else {
            if frozen.is_none()
                && let Some(scope) = &self.store.requested_scope
            {
                page.subtitle = "No launchable preview yet · e edit scope · p retry".into();
                let mut row = Row::new(
                    "scope",
                    "Requested scope",
                    scope::requested(scope).unwrap_or_default(),
                );
                let mut text = json(scope);
                if let Some(error) = &self.store.preview_error {
                    row = row.badge(Tone::Fail, "Rejected");
                    text = format!("{error}\n\n{text}");
                }
                page.push(row.detail(text).open("Inspect", Cmd::Inspect));
                page.action('e', "Edit scope", Cmd::scope(scope.clone()));
                page.action('p', "Recompute", Cmd::preview(scope.clone()));
            }
            return page;
        };
        if let Some(slice) = scope::label(plan) {
            page.title.push_str(&format!(" · {slice}"));
        }
        let n = plan.assignments.len();
        let blocked = plan
            .assignments
            .iter()
            .filter(|a| !a.blocked.is_empty())
            .count();
        let selected = plan
            .obligations
            .iter()
            .filter(|o| o.disposition == Disposition::Selected)
            .count();
        page.subtitle = format!(
            "{}{} · {blocked} blocked · {selected} of {} selected · r{}",
            if plan.truncated { "Partial · " } else { "" },
            quantity(n, "job"),
            quantity(plan.obligations.len(), "obligation"),
            plan.revision
        );
        if frozen.is_none() {
            let button = Button::new('s', "Start run", Cmd::Start)
                .require(
                    plan.revision == self.detail.target.revision,
                    "Definition changed. Preview the scope again",
                )
                .require(
                    !plan.truncated,
                    "Narrow a truncated preview before starting",
                )
                .require(n > 0, "Empty selection. Edit scope first");
            page.actions.push(self.operator(button));
            page.action('e', "Edit scope", Cmd::scope(plan.scope.clone()));
            page.action('p', "Recompute", Cmd::preview(plan.scope.clone()));
        }
        page.action('M', "Matrix", Cmd::Go(Page::Matrix(source)));
        let scope = format!(
            "{}Source  {}\nRevision  {}\nCompiler  {}\nDigest  {}\n\n{}\n\n{}",
            scope::description(plan),
            optional(&plan.source, "Unspecified"),
            source_revision(&plan.source_revision),
            plan.compiler,
            plan.digest,
            json(&plan.scope),
            plan.warnings.join("\n")
        );
        page.push(
            Row::new(
                "scope",
                "Scope and warnings",
                quantity(plan.warnings.len(), "warning"),
            )
            .detail(scope)
            .open("Inspect", Cmd::Inspect),
        );
        if n == 0 {
            page.push(
                Row::new(
                    "empty",
                    "Empty selection",
                    "Check filters, enabled test cases and Host eligibility",
                )
                .badge(Tone::Warn, "! Empty"),
            );
        }
        for assignment in &plan.assignments {
            let mut text = format!(
                "{}\nTest Hosts  {}\nBuild Hosts  {}\nDependencies  {}\nThreshold  {} of {}\n\n{}",
                assignment.blocked,
                join(&assignment.hosts, "No candidates"),
                join(&assignment.build_hosts, "None"),
                join(&assignment.requires, "None"),
                assignment.min_pass,
                quantity(assignment.trials as usize, "trial"),
                assignment.display_reasons().collect::<Vec<_>>().join("\n")
            );
            if let Some(case) = plan
                .definition
                .cases
                .iter()
                .find(|c| c.key == assignment.case)
            {
                text.push_str(&format!(
                    "\n\nClaims\n{}\n\nSteps, drivers and permissions\n{}",
                    json(&case.claims),
                    json(case)
                ));
            }
            let mut row = Row::new(
                &assignment.key,
                &assignment.case,
                labels(&assignment.config),
            )
            .detail(text);
            if !assignment.blocked.is_empty() {
                row = row.badge(Tone::Warn, "! Blocked");
            }
            let job = frozen.and_then(|id| self.store.run(id)).and_then(|run| {
                run.jobs
                    .iter()
                    .find(|j| j.assignment_key == assignment.key)
                    .map(|job| (run.id, job.id))
            });
            row = if let Some((run, job)) = job {
                row.open("Job", Cmd::Go(Page::Job(run, job)))
            } else {
                row.open("Inspect", Cmd::Inspect)
            };
            page.push(row);
        }
        for obligation in plan
            .obligations
            .iter()
            .filter(|o| o.disposition != Disposition::Selected)
        {
            page.push(
                Row::new(
                    format!("o-{}", obligation.key),
                    &obligation.behavior,
                    labels(&obligation.config),
                )
                .badge(Tone::Muted, format!("– {}", obligation.disposition))
                .detail(json(obligation))
                .open("Inspect", Cmd::Inspect),
            );
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_keep_their_blue_activity_and_frozen_scope() {
        let session = Session::default();
        let detail = TargetDetail::default();
        let mut store = Store::default();
        store.set_detail(Box::new(detail.clone()));
        let mut run = Run::default();
        run.plan.obligations.push(Obligation {
            key: "one".into(),
            action: "open".into(),
            behavior: "read".into(),
            ..Obligation::default()
        });
        run.plan.assignments.push(Assignment {
            key: "assignment".into(),
            case: "sample".into(),
            checks: vec![PlannedCheck {
                key: "check".into(),
                obligation: "one".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        run.jobs.push(Job {
            assignment_key: "assignment".into(),
            ..Default::default()
        });
        for (key, actual) in [("check", "recorded"), ("unrelated", "elsewhere")] {
            run.assessment.checks.push(CheckResult {
                key: key.into(),
                assignment_key: "assignment".into(),
                behavior: "read".into(),
                actual: actual.into(),
                provisional: true,
                ..Default::default()
            });
        }
        run.assessment.cells.push(Cell {
            obligation: "one".into(),
            verdict: Verdict::Fail,
            reason: "Missing or conflicting planned checks".into(),
            active: true,
            ..Cell::default()
        });
        let run_id = run.id;
        let source = Matrix::Frozen(run_id);
        store.put_run(Box::new(run));
        let ctx = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        let page = ctx.matrix(source, None);
        assert_eq!(page.legend.len(), 6);
        assert_eq!(page.rows[0].lights, [(Light::Red, true)]);
        assert!(page.rows[0].status.contains("Provisional AI"));
        assert!(page.rows[0].detail.contains("1 failed"));
        assert!(page.rows[0].detail.contains("Operation  open"));
        assert!(page.rows[0].detail.contains("Expected behaviors  read"));
        assert_eq!(ctx.grid(source).rows[0].lights, [(Light::Red, true)]);
        assert!(ctx.grid(source).rows[0].detail.contains("Provisional AI"));
        let cell = ctx.cell(source, &page.rows[0].id);
        assert!(cell.actions.is_empty());
        assert!(cell.rows[0].status.contains("Provisional AI"));
        assert!(
            cell.rows[0]
                .detail
                .contains("Missing or conflicting planned assertions")
        );
        assert_eq!(
            store.run(run_id).unwrap().assessment.cells[0].reason,
            "Missing or conflicting planned checks"
        );
        assert!(cell.rows[1].detail.contains("recorded"));
        assert!(!cell.rows[1].detail.contains("elsewhere"));
    }

    #[test]
    fn preview_cannot_launch_empty_truncated_or_stale_scope() {
        let session = Session::default();
        let mut detail = TargetDetail::default();
        detail.target.access = Access::Operator;
        let mut store = Store::default();
        for (n, revision, truncated, enabled) in [
            (0, 0, false, false),
            (1, 0, true, false),
            (1, 1, false, false),
            (1, 0, false, true),
        ] {
            store.preview = Some(Box::new(Plan {
                assignments: vec![Assignment::default(); n],
                revision,
                truncated,
                ..Plan::default()
            }));
            let ctx = Context {
                session: &session,
                store: &store,
                detail: &detail,
            };
            let page = ctx.plan(None);
            assert_eq!(
                page.actions
                    .iter()
                    .find(|b| b.key == 's')
                    .unwrap()
                    .disabled
                    .is_none(),
                enabled
            );
        }
    }
}
