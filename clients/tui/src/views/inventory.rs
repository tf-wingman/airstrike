use super::*;
use serde_json::Value;

pub(super) fn provenance(origin: Option<Origin>, note: String) -> String {
    match origin {
        Some(Origin::Inferred) => format!("Inferred · {note}"),
        Some(Origin::Approved) => format!("Approved · {note}"),
        _ => note,
    }
}

fn title(section: Section) -> &'static str {
    match section {
        Section::Hosts => Workspace::Hosts.label(),
        Section::Resources => "Other resources",
        Section::Cases => Workspace::Cases.label(),
        Section::Campaigns => "Campaigns",
        Section::Actions => "Operations",
        Section::Behaviors => "Expected Behaviors",
        Section::Dimensions => "Parameters",
        Section::Exclusions => "Exclusions",
        Section::Agents => "Agents",
        Section::Programs => Workspace::Programs.label(),
    }
}

fn scope(section: Section, key: &str) -> Option<LaunchScope> {
    let mut scope = LaunchScope::default();
    match section {
        Section::Hosts => scope.host = key.into(),
        Section::Cases => scope.cases.push(key.into()),
        Section::Campaigns => scope.campaign = key.into(),
        Section::Behaviors => scope.behaviors.push(key.into()),
        _ => return None,
    }
    Some(scope)
}

impl Context<'_> {
    fn approval(&self, section: Section, key: &str, origin: Origin, record: &Value) -> Button {
        let request = format!(
            "/approve {} {key} @{}",
            section.protocol_kind(),
            self.detail.target.revision
        );
        let mut button = self.coordinator_draft('U', "Draft approval", request);
        if section.owner_approval() {
            button = self.owner(button);
        }
        button = button.require(origin != Origin::Approved, "Already approved");
        if section.owner_approval() {
            button = button.require(
                origin == Origin::Inferred,
                "Only inferred drafts need approval",
            );
        }
        match section {
            Section::Hosts => {
                button = button.require(record["binding"] == "", "Only unbound Hosts are eligible")
            }
            Section::Resources => {
                button = button.require(
                    record["disabled"] == true,
                    "Only disabled resources are eligible",
                )
            }
            Section::Campaigns => {
                button = button.require(
                    record["retired"] == false,
                    "Retired Campaigns are ineligible",
                )
            }
            Section::Programs => {
                button = button.require(
                    record["active"] == false,
                    "Only inactive Program clones are eligible",
                )
            }
            _ => {}
        }
        button
    }

    pub(super) fn write_entry(&self, section: Section, button: Button) -> Button {
        self.operator(button.require(
            section.allowed(self.detail.target.access),
            if matches!(section, Section::Hosts | Section::Resources) {
                "Owner access required"
            } else {
                "Operator access required"
            },
        ))
    }

    pub(super) fn entry_buttons(&self, section: Section, key: &str) -> Vec<Button> {
        let mut commands = vec![];
        if let Some(selection) = scope(section, key) {
            commands.push(Button::new(
                's',
                "Preview run",
                Cmd::preview(selection.clone()),
            ));
            commands.push(Button::new('S', "Narrow scope", Cmd::scope(selection)));
        }
        if section == Section::Hosts {
            commands.push(self.operator(Button::new(
                'v',
                "Verify Host",
                Cmd::Probe(key.to_owned()),
            )));
        }
        commands.extend([
            self.write_entry(
                section,
                Button::new('e', "Edit", Cmd::Edit(section, key.to_owned(), false)),
            ),
            self.write_entry(
                section,
                Button::new('E', "Edit JSON", Cmd::Edit(section, key.to_owned(), true)),
            ),
            self.write_entry(
                section,
                Button::new('y', "Duplicate", Cmd::Duplicate(section, key.to_owned())),
            ),
            self.coordinator_draft(
                'C',
                "Ask Coordinator",
                format!(
                    "Review {} {key} at Target revision {}. ",
                    section.label(),
                    self.detail.target.revision
                ),
            ),
            self.write_entry(
                section,
                Button::new('D', "Remove", Cmd::Remove(section, key.to_owned())),
            ),
        ]);
        commands
    }

    pub(super) fn record(
        &self,
        section: Section,
        key: &str,
        title: &str,
        note: impl Into<String>,
        value: &impl Serialize,
    ) -> Row {
        let mut row = Row::new(key, name(key, title), note)
            .detail(json(value))
            .open("Details", Cmd::Go(Page::Detail(section, key.into())));
        row.actions.extend(self.entry_buttons(section, key));
        row
    }

    pub fn bindings(&self) -> Sheet {
        let mut page = Sheet::new(
            "Trusted Host bindings",
            "Managed by the server operator. Register a Host to use a profile.",
            "The operator has exposed no binding profiles.",
        );
        for binding in &self.store.bindings {
            let mut seed = Section::Hosts.blank();
            seed["binding"] = Value::from(binding.key.clone());
            seed["name"] = Value::from(binding.name.clone());
            seed["transport"] = Value::from(binding.transport.to_string());
            seed["platform"] = Value::from(binding.platform.clone());
            seed["architecture"] = Value::from(binding.architecture.clone());
            let assigned = self
                .detail
                .definition
                .hosts
                .iter()
                .find(|h| h.binding == binding.key);
            let (tone, status) = if !binding.enabled {
                (Tone::Warn, "Disabled")
            } else if assigned.is_some() {
                (Tone::Muted, "Bound")
            } else {
                (Tone::Accent, "Available")
            };
            let mut row = Row::new(
                &binding.key,
                name(&binding.key, &binding.name),
                format!(
                    "{} · {} {}",
                    binding.transport, binding.platform, binding.architecture
                ),
            )
            .badge(tone, status)
            .detail(json(binding))
            .button(
                self.write_entry(
                    Section::Hosts,
                    Button::new('a', "Register Host", Cmd::Add(Section::Hosts, Some(seed)))
                        .require(assigned.is_none(), "Already linked to a Host")
                        .require(binding.enabled, "Binding disabled"),
                ),
            );
            if let Some(host) = assigned {
                row = row.open(
                    "Host",
                    Cmd::Go(Page::Detail(Section::Hosts, host.key.clone())),
                );
            }
            page.push(row);
        }
        page
    }

    pub fn inventory(&self, section: Section) -> Sheet {
        let def = &self.detail.definition;
        let mut page = Sheet::new(
            title(section),
            format!(
                "Working r{} · edits apply to future plans",
                self.detail.target.revision
            ),
            format!(
                "No {}s yet. Use a to add one.",
                section.label().to_ascii_lowercase()
            ),
        );
        page.actions.push(self.write_entry(
            section,
            Button::new(
                'a',
                format!("Add {}", section.label()),
                Cmd::Add(section, None),
            ),
        ));
        match section {
            Section::Hosts => {
                page.action('b', "Bindings", Cmd::Go(Page::Bindings));
                page.action(
                    'x',
                    "Other resources",
                    Cmd::Go(Page::Collection(Section::Resources)),
                );
                for host in &def.hosts {
                    let probe = self.store.probes.get(&host.key);
                    let status = if host.disabled {
                        (Tone::Muted, "Disabled")
                    } else if host.binding.is_empty() {
                        (Tone::Warn, "Unbound")
                    } else if let Some(p) = probe {
                        if p.available {
                            (Tone::Good, "Verified")
                        } else {
                            (Tone::Warn, "Unavailable")
                        }
                    } else {
                        (Tone::Idle, "Unverified")
                    };
                    let note = format!(
                        "{} · {} {} · {} slots",
                        host.transport,
                        host.platform,
                        host.architecture,
                        host.parallelism.max(1)
                    );
                    let mut row = self
                        .record(
                            section,
                            &host.key,
                            &host.name,
                            provenance(host.origin, note),
                            host,
                        )
                        .badge(status.0, status.1);
                    let resources = def
                        .resources
                        .iter()
                        .filter(|r| r.hosts.is_empty() || r.hosts.contains(&host.key))
                        .map(|r| r.key.clone())
                        .collect::<Vec<_>>();
                    row.detail = format!(
                        "Resources  {}\n{}\n{}",
                        join(&resources, "None"),
                        probe
                            .map(|p| format!("{} · {}", p.observed_at, p.message))
                            .unwrap_or_default(),
                        row.detail
                    );
                    page.push(row);
                }
            }
            Section::Resources => {
                page.action('b', "Host tree", Cmd::Go(Page::Collection(Section::Hosts)));
                for resource in &def.resources {
                    let mut row = self.record(
                        section,
                        &resource.key,
                        &resource.name,
                        provenance(resource.origin, join(&resource.hosts, "All Hosts")),
                        resource,
                    );
                    row = if resource.disabled {
                        row.badge(Tone::Muted, "Disabled")
                    } else {
                        row.badge(
                            Tone::Accent,
                            format!("{} {}", resource.capacity, resource.unit),
                        )
                    };
                    page.push(row);
                }
            }
            Section::Actions => {
                for action in &def.actions {
                    let count = def
                        .behaviors
                        .iter()
                        .filter(|b| b.action == action.key)
                        .count();
                    page.push(
                        self.record(
                            section,
                            &action.key,
                            &action.name,
                            quantity(count, "expected behavior"),
                            action,
                        )
                        .badge(Tone::Muted, action.origin.to_string()),
                    );
                }
            }
            Section::Behaviors => {
                for behavior in &def.behaviors {
                    let cases = def
                        .cases
                        .iter()
                        .filter(|case| {
                            case.steps
                                .iter()
                                .any(|step| step.behaviors.contains(&behavior.key))
                        })
                        .count();
                    page.push(
                        self.record(
                            section,
                            &behavior.key,
                            &behavior.name,
                            provenance(
                                Some(behavior.origin),
                                format!("{} · {}", behavior.action, quantity(cases, "test case")),
                            ),
                            behavior,
                        )
                        .badge(Tone::Accent, behavior.expectation.to_string()),
                    );
                }
            }
            Section::Dimensions => {
                for dimension in &def.dimensions {
                    page.push(self.record(
                        section,
                        &dimension.key,
                        &dimension.name,
                        provenance(dimension.origin, dimension.values.join(", ")),
                        dimension,
                    ));
                }
            }
            Section::Exclusions => {
                for exception in &def.exclusions {
                    page.push(
                        self.record(section, &exception.key, "", &exception.reason, exception)
                            .badge(
                                Tone::Muted,
                                if exception.invalid {
                                    "Invalid"
                                } else {
                                    "Excluded"
                                },
                            ),
                    );
                }
            }
            Section::Cases => {
                for case in &def.cases {
                    let history = self
                        .store
                        .history
                        .rows
                        .iter()
                        .filter(|run| run.cases.contains(&case.key))
                        .count();
                    let note = format!(
                        "{} · {}",
                        quantity(case.steps.len(), "step"),
                        self.run_count(history)
                    );
                    page.push(
                        self.record(section, &case.key, &case.name, note, case)
                            .badge(
                                Tone::Muted,
                                if case.disabled {
                                    "Disabled".into()
                                } else {
                                    case.origin.to_string()
                                },
                            ),
                    );
                }
            }
            Section::Campaigns => {
                for campaign in &def.campaigns {
                    let note = provenance(
                        campaign.origin,
                        join(&campaign.cases, "All matching test cases"),
                    );
                    page.push(
                        self.record(section, &campaign.key, &campaign.name, note, campaign)
                            .badge(
                                Tone::Muted,
                                if campaign.retired {
                                    "Retired".into()
                                } else {
                                    campaign.policy.to_string()
                                },
                            ),
                    );
                }
            }
            Section::Agents => return self.agents(),
            Section::Programs => return self.programs(),
        }
        if matches!(
            section,
            Section::Actions | Section::Behaviors | Section::Dimensions | Section::Exclusions
        ) {
            rule_actions(&mut page);
        }
        page
    }

    pub fn detail(&self, section: Section, key: &str) -> Sheet {
        let def = &self.detail.definition;
        let mut page = Sheet::new(
            format!("{} · {key}", section.label()),
            "Working definition and related records",
            "This record has been removed from the working definition.",
        );
        let Some(value) = section.find(def, key) else {
            return page;
        };
        page.actions.extend(self.entry_buttons(section, key));
        if matches!(
            section,
            Section::Hosts | Section::Cases | Section::Campaigns
        ) {
            self.history_action(&mut page);
        }
        let mut definition = Row::new(
            "definition",
            "Definition",
            format!("r{}", self.detail.target.revision),
        )
        .open("Inspect", Cmd::Inspect);
        let mut text = json(&value);
        if let Some(origin) = section.origin(&value) {
            page.actions
                .push(self.approval(section, key, origin, &value));
            let (tone, label) = match origin {
                Origin::Manual => (Tone::Muted, "Manual"),
                Origin::Inferred => (Tone::Accent, "Inferred"),
                Origin::Approved => (Tone::Good, "Approved"),
            };
            definition = definition.badge(tone, label);
            if origin != Origin::Manual {
                text = format!("Saving direct edits marks this entry as manual.\n\n{text}");
            }
        }
        page.push(definition.detail(text));
        let link = |section: Section, key: &str, title: &str, note: String| {
            Row::new(
                format!("{}-{key}", section.collection()),
                name(key, title),
                note,
            )
            .open(section.label(), Cmd::Go(Page::Detail(section, key.into())))
        };
        match section {
            Section::Hosts => {
                if let Some(result) = self.store.probes.get(key) {
                    page.push(
                        Row::new("probe", "Last verification", result.observed_at.to_string())
                            .badge(
                                if result.available {
                                    Tone::Good
                                } else {
                                    Tone::Warn
                                },
                                if result.available {
                                    "Available"
                                } else {
                                    "Unavailable"
                                },
                            )
                            .detail(json(result))
                            .open("Inspect", Cmd::Inspect),
                    );
                }
                page.action('b', "Bindings", Cmd::Go(Page::Bindings));
                let mut seed = Section::Resources.blank();
                seed["hosts"] = serde_json::json!([key]);
                page.actions.push(self.write_entry(
                    Section::Resources,
                    Button::new(
                        'a',
                        "Attach resource",
                        Cmd::Add(Section::Resources, Some(seed)),
                    ),
                ));
                for r in def
                    .resources
                    .iter()
                    .filter(|r| r.hosts.is_empty() || r.hosts.iter().any(|k| k == key))
                {
                    page.push(
                        link(
                            Section::Resources,
                            &r.key,
                            &r.name,
                            format!("{} {}", r.capacity, r.unit),
                        )
                        .detail(json(r)),
                    );
                }
            }
            Section::Resources => {
                let resource = &value["hosts"];
                for host in &def.hosts {
                    if resource
                        .as_array()
                        .is_some_and(|ids| ids.is_empty() || ids.iter().any(|id| *id == host.key))
                    {
                        page.push(
                            link(
                                Section::Hosts,
                                &host.key,
                                &host.name,
                                format!("{} · {}", host.transport, host.platform),
                            )
                            .detail(json(host)),
                        );
                    }
                }
            }
            Section::Cases => {
                if let Some(case) = def.cases.iter().find(|c| c.key == key) {
                    page.actions.push(self.operator(Button::new(
                        'a',
                        "Add step",
                        Cmd::Step(key.into(), None),
                    )));
                    for (index, step) in case.steps.iter().enumerate() {
                        let mut text = json(step);
                        for b in def
                            .behaviors
                            .iter()
                            .filter(|b| step.behaviors.contains(&b.key))
                        {
                            text.push_str(&format!(
                                "\n\nAssertion · {} · {}\n{}",
                                b.key,
                                b.expectation,
                                json(&b.check)
                            ));
                        }
                        page.push(
                            Row::new(
                                format!("step-{}", step.key),
                                format!("{}. {}", index + 1, name(&step.key, &step.name)),
                                &step.action,
                            )
                            .detail(text)
                            .open("Inspect", Cmd::Inspect)
                            .button(self.operator(Button::new(
                                'w',
                                "Edit step",
                                Cmd::Step(key.into(), Some(step.key.clone())),
                            )))
                            .button(
                                self.operator(
                                    Button::new(
                                        'X',
                                        "Remove step",
                                        Cmd::RemoveStep(key.into(), step.key.clone()),
                                    )
                                    .require(case.steps.len() > 1, "Keep at least one step"),
                                ),
                            ),
                        );
                    }
                }
            }
            Section::Campaigns => {
                if let Some(campaign) = def.campaigns.iter().find(|c| c.key == key) {
                    for case in def
                        .cases
                        .iter()
                        .filter(|c| campaign.cases.is_empty() || campaign.cases.contains(&c.key))
                    {
                        page.push(
                            link(
                                Section::Cases,
                                &case.key,
                                &case.name,
                                "Candidate · preview to verify".into(),
                            )
                            .detail(json(case)),
                        );
                    }
                }
            }
            Section::Actions => {
                let mut seed = Section::Behaviors.blank();
                seed["action"] = Value::from(key);
                page.actions.push(self.operator(Button::new(
                    'a',
                    "Add expected behavior",
                    Cmd::Add(Section::Behaviors, Some(seed)),
                )));
                for b in def.behaviors.iter().filter(|b| b.action == key) {
                    page.push(
                        link(
                            Section::Behaviors,
                            &b.key,
                            &b.name,
                            b.expectation.to_string(),
                        )
                        .detail(json(b)),
                    );
                }
            }
            Section::Behaviors => {
                for case in def
                    .cases
                    .iter()
                    .filter(|c| c.steps.iter().any(|s| s.behaviors.iter().any(|b| b == key)))
                {
                    page.push(
                        link(
                            Section::Cases,
                            &case.key,
                            &case.name,
                            "Mapped test case".into(),
                        )
                        .detail(json(case)),
                    );
                }
                let mut seed = Section::Cases.blank();
                seed["steps"][0]["action"] = value["action"].clone();
                seed["steps"][0]["behaviors"] = serde_json::json!([key]);
                page.actions.push(self.operator(Button::new(
                    'a',
                    "Add test case",
                    Cmd::Add(Section::Cases, Some(seed)),
                )));
            }
            _ => {}
        }
        for (index, summary) in self.store.related(section, key).into_iter().enumerate() {
            let mut row = run_row(summary);
            if section == Section::Hosts {
                // Lowercase v verifies the Host. Keep the report available.
                for action in row.actions.iter_mut().filter(|a| a.key == 'v') {
                    action.key = 'V';
                }
            }
            page.push(row);
            if index >= 3 {
                continue;
            }
            let Some(run) = self.store.run(summary.id) else {
                continue;
            };
            let assignments = run
                .plan
                .assignments
                .iter()
                .map(|item| (item.key.as_str(), item))
                .collect::<std::collections::HashMap<_, _>>();
            let provisional = run
                .assessment
                .checks
                .iter()
                .filter(|check| check.provisional)
                .map(|check| check.assignment_key.as_str())
                .collect::<std::collections::HashSet<_>>();
            for job in &run.jobs {
                let Some(assignment) = assignments.get(job.assignment_key.as_str()) else {
                    continue;
                };
                if section == Section::Cases && assignment.case != key {
                    continue;
                }
                let pinned = run.plan.scope.host == key && job.host.is_empty();
                if section == Section::Hosts && job.host != key && job.build_host != key && !pinned
                {
                    continue;
                }
                let host = if job.host.is_empty() {
                    "Waiting for placement"
                } else {
                    &job.host
                };
                let claims = run
                    .plan
                    .definition
                    .cases
                    .iter()
                    .find(|case| case.key == assignment.case)
                    .map(|case| json(&case.claims))
                    .unwrap_or_default();
                let info = format!(
                    "Run  {}\nJob  {}\nTest Host  {host}\nBuild Host  {}\n{}\n\n{}\n\nFrozen resource claims\n{claims}",
                    run.id,
                    job.id,
                    job.build_host,
                    labels(&assignment.config),
                    job.reason
                );
                let (tone, status) = if job.quarantined {
                    (Tone::Warn, "! Quarantine recorded".to_owned())
                } else {
                    (super::run::state_tone(job.status), job.status.to_string())
                };
                let status =
                    super::run::judgment(status, provisional.contains(job.assignment_key.as_str()));
                page.push(
                    Row::new(
                        job.id,
                        format!("  ↳ {}", assignment.case),
                        format!("{host} · {}", labels(&assignment.config)),
                    )
                    .badge(tone, status)
                    .detail(info)
                    .open("Job", Cmd::Go(Page::Job(run.id, job.id)))
                    .action(
                        'l',
                        "Job logs",
                        super::run::logs(run.id, Some(job.id), None),
                    ),
                );
            }
        }
        page
    }
}

pub(super) fn rule_actions(page: &mut Sheet) {
    for (key, section) in [
        ('A', Section::Actions),
        ('B', Section::Behaviors),
        ('X', Section::Dimensions),
        ('Z', Section::Exclusions),
    ] {
        page.action(key, title(section), Cmd::Go(Page::Collection(section)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_names_keep_the_original_approval_keys() {
        let session = Session::default();
        let store = Store::default();
        let mut detail = TargetDetail::default();
        detail.target.revision = 12;
        detail.definition.agents.push(Agent {
            role: AgentRole::Coordinator,
            key: "lead".into(),
            ..Default::default()
        });
        let ctx = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        for (section, label, kind) in [
            (Section::Dimensions, "Parameter", "dimension"),
            (Section::Actions, "Operation", "action"),
            (Section::Behaviors, "Expected Behavior", "behavior"),
            (Section::Cases, "Test Case", "case"),
        ] {
            let page = ctx.inventory(section);
            assert_eq!(page.title, format!("{label}s"));
            assert!(
                page.actions
                    .iter()
                    .any(|b| b.label == format!("Add {label}"))
            );
            assert_eq!(section.collection(), format!("{kind}s"));
            let button = ctx.approval(section, "entry", Origin::Inferred, &Value::Null);
            assert!(
                matches!(button.action, Cmd::Compose(_, prompt) if prompt == format!("/approve {kind} entry @12"))
            );
        }
    }

    #[test]
    fn all_eight_protected_collections_explain_manual_correction_without_elevating_approval() {
        use crate::draft::{Draft, StepDraft};
        let session = Session::default();
        let store = Store::default();
        for section in [
            Section::Hosts,
            Section::Resources,
            Section::Dimensions,
            Section::Actions,
            Section::Behaviors,
            Section::Cases,
            Section::Campaigns,
            Section::Programs,
        ] {
            let mut record = section.blank();
            record["key"] = serde_json::json!("draft");
            record["origin"] = serde_json::json!("inferred");
            let mut def = serde_json::json!(Definition::default());
            def[section.collection()] = serde_json::json!([record]);
            let mut detail = TargetDetail {
                definition: serde_json::from_value(def).unwrap(),
                ..Default::default()
            };
            detail.target.access = Access::Owner;
            for raw in [false, true] {
                let (_, form) = Draft::item(&detail, section, Some("draft"), None, raw).unwrap();
                assert!(form.title.contains("inferred → manual on edit"));
            }
            let (_, mut copy) = Draft::item(&detail, section, None, Some(record), true).unwrap();
            assert_eq!(
                section.origin(&copy.values().unwrap()),
                Some(Origin::Manual)
            );
            if section == Section::Cases {
                let step = StepDraft::existing(&detail, "draft", Some("first")).unwrap();
                assert!(step.form("echo").unwrap().title.contains("manual on edit"));
            }
            detail.target.access = Access::Operator;
            detail.definition.agents.push(Agent {
                role: AgentRole::Coordinator,
                key: "lead".into(),
                ..Default::default()
            });
            let ctx = Context {
                session: &session,
                store: &store,
                detail: &detail,
            };
            let page = ctx.detail(section, "draft");
            assert!(page.rows[0].detail.contains("marks this entry as manual"));
            let approve = page.actions.iter().find(|a| a.key == 'U').unwrap();
            assert_eq!(
                approve.disabled.is_none(),
                matches!(
                    section,
                    Section::Actions | Section::Behaviors | Section::Cases
                )
            );
        }
    }

    #[test]
    fn ask_uses_an_enabled_coordinator_role_instead_of_a_conventional_key() {
        let session = Session::default();
        let store = Store::default();
        let mut detail = TargetDetail::default();
        detail.target.access = Access::Operator;
        detail.definition.agents.push(Agent {
            key: "coordinator".into(),
            role: AgentRole::Analyst,
            ..Default::default()
        });
        for enabled in [false, true] {
            if enabled {
                detail.definition.agents.push(Agent {
                    key: "lead".into(),
                    role: AgentRole::Coordinator,
                    ..Default::default()
                });
            }
            let ctx = Context {
                session: &session,
                store: &store,
                detail: &detail,
            };
            let commands = ctx.entry_buttons(Section::Hosts, "runner");
            let ask = commands.iter().find(|c| c.key == 'C').unwrap();
            assert_eq!(ask.disabled.is_none(), enabled);
            if enabled {
                assert!(matches!(&ask.action, Cmd::Compose(key, _) if key == "lead"));
            }
        }
    }

    #[test]
    fn owner_approval_uses_the_presented_inferred_draft_and_never_enables_a_host() {
        let session = Session::default();
        let store = Store::default();
        let mut detail = TargetDetail::default();
        detail.target.revision = 19;
        detail.definition.agents.push(Agent {
            role: AgentRole::Coordinator,
            key: "lead".into(),
            ..Default::default()
        });
        detail.definition.hosts.push(Host {
            key: "proposed".into(),
            origin: Some(Origin::Inferred),
            ..Default::default()
        });
        for access in [Access::Viewer, Access::Operator, Access::Owner] {
            detail.target.access = access;
            let ctx = Context {
                session: &session,
                store: &store,
                detail: &detail,
            };
            let page = ctx.detail(Section::Hosts, "proposed");
            assert_eq!(page.rows[0].status, "Inferred");
            assert!(page.rows[0].detail.contains("marks this entry as manual"));
            let draft = page.actions.iter().find(|a| a.key == 'U').unwrap();
            assert_eq!(draft.disabled.is_none(), access == Access::Owner);
            assert!(
                matches!(&draft.action,Cmd::Compose(agent,prompt) if agent=="lead" && prompt=="/approve host proposed @19")
            );
        }
        let ctx = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        for (kind, field, eligible, blocked) in [
            (
                Section::Hosts,
                "binding",
                serde_json::json!(""),
                serde_json::json!("runner"),
            ),
            (
                Section::Resources,
                "disabled",
                serde_json::json!(true),
                serde_json::json!(false),
            ),
            (
                Section::Campaigns,
                "retired",
                serde_json::json!(false),
                serde_json::json!(true),
            ),
            (
                Section::Programs,
                "active",
                serde_json::json!(false),
                serde_json::json!(true),
            ),
        ] {
            let mut record = kind.blank();
            record[field] = eligible;
            assert!(
                ctx.approval(kind, "key", Origin::Inferred, &record)
                    .disabled
                    .is_none()
            );
            assert!(
                ctx.approval(kind, "key", Origin::Manual, &record)
                    .disabled
                    .is_some()
            );
            record[field] = blocked;
            assert!(
                ctx.approval(kind, "key", Origin::Inferred, &record)
                    .disabled
                    .is_some()
            );
        }
    }

    #[test]
    fn host_launch_is_pinned_and_case_history_keeps_the_run_link() {
        let session = Session::default();
        let mut detail = TargetDetail::default();
        detail.definition.hosts.push(Host {
            key: "primary".into(),
            ..Host::default()
        });
        detail.definition.cases.push(TestCase {
            key: "happy".into(),
            ..TestCase::default()
        });
        let mut store = Store::default();
        let id = Uuid::new_v4();
        store.history.rows.push(RunSummary {
            id,
            cases: vec!["happy".into()],
            ..RunSummary::default()
        });
        let ctx = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        let hosts = ctx.inventory(Section::Hosts);
        let button = |key| hosts.rows[0].actions.iter().find(|b| b.key == key).unwrap();
        assert!(matches!(&button('s').action,Cmd::Preview(scope) if scope.host == "primary"));
        assert!(button('v').disabled.is_some());
        let history = ctx.detail(Section::Cases, "happy");
        assert!(
            matches!(history.rows.last().unwrap().actions[0].action, Cmd::Go(Page::Run(run)) if run == id)
        );
    }

    #[test]
    fn a_host_history_links_only_its_own_jobs_with_frozen_placement() {
        let session = Session::default();
        let mut detail = TargetDetail::default();
        detail.definition.hosts.push(Host {
            key: "primary".into(),
            ..Default::default()
        });
        let mut store = Store::default();
        store.set_detail(Box::new(detail.clone()));
        let run_id = Uuid::new_v4();
        let job_id = Uuid::new_v4();
        let mut run = Run {
            id: run_id,
            ..Default::default()
        };
        run.plan.assignments.push(Assignment {
            key: "assignment".into(),
            case: "read".into(),
            ..Default::default()
        });
        run.assessment.checks.push(CheckResult {
            assignment_key: "assignment".into(),
            provisional: true,
            ..Default::default()
        });
        for (id, host) in [(job_id, "primary"), (Uuid::new_v4(), "other")] {
            run.jobs.push(Job {
                id,
                host: host.into(),
                assignment_key: "assignment".into(),
                ..Default::default()
            });
        }
        store.history.rows.push(RunSummary::from(&run));
        store.put_run(Box::new(run));
        let context = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        let sheet = context.detail(Section::Hosts, "primary");
        let jobs = sheet
            .rows
            .iter()
            .flat_map(|row| &row.actions)
            .filter_map(|action| match action.action {
                Cmd::Go(Page::Job(run, job)) => Some((run, job)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(jobs, [(run_id, job_id)]);
        assert!(sheet.rows.last().unwrap().status.contains("Provisional AI"));
        assert!(sheet.rows[1].actions.iter().all(|a| a.key != 'v'));
    }
}
