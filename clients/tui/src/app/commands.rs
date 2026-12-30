use super::*;
use crate::{
    draft::{self, Section},
    views,
};
use airstrike_model::{
    Access, ChangeMembership, CommandKind, Control, IncidentAction, MessageStatus, ProbeRequest,
    StartRun, TargetDetail, UpdateTarget,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

fn incident_note(command: IncidentCommand) -> (&'static str, bool) {
    match command {
        IncidentCommand::Note => ("Add information to the timeline", true),
        IncidentCommand::Investigate => (
            "Provide new evidence for the Solver. This can call a model.",
            false,
        ),
        IncidentCommand::Review => (
            "Ask the Incident Reviewer about repeated problems. This can call a model.",
            false,
        ),
        IncidentCommand::Propose => (
            "Describe the exact effect, risks, rollback and verification",
            true,
        ),
        IncidentCommand::Approve | IncidentCommand::Deny => (
            "Only the displayed proposal and revision will be considered",
            false,
        ),
        IncidentCommand::Resolve => (
            "Describe independent verification. This can release quarantined resources.",
            true,
        ),
        IncidentCommand::Dismiss => ("Give a reason for dismissal", true),
    }
}

impl App {
    pub(super) fn detail(&self) -> Result<&TargetDetail> {
        self.work
            .store
            .detail
            .as_deref()
            .context("Open a Target first")
    }

    pub(super) fn edit(&mut self, purpose: Purpose, form: Form) {
        self.dialog = Some(Dialog {
            purpose,
            form,
            previous: None,
        });
    }

    fn draft(&mut self, (draft, form): (Draft, Form)) {
        self.edit(Purpose::Draft(Box::new(draft)), form);
    }

    fn export(&mut self, purpose: Purpose, label: &str) {
        self.edit(
            purpose,
            Form::new(
                label,
                json!(""),
                vec![
                    Entry::new("", "New file", Kind::Text)
                        .required()
                        .help("Local path. Existing files are preserved."),
                ],
            )
            .submit_label("Export"),
        );
    }

    pub(super) fn act(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Go(Page::Calibration(id)) => self.compare_judgments(id),
            Command::Go(page) => self.work.open(page),
            Command::Tick => self.tick_requirement()?,
            Command::SetIntent => self.intent_dialog()?,
            Command::BulkTick => self.bulk_dialog()?,
            Command::MatrixOffset(offset) => {
                let position = &mut self.work.route.position;
                position.matrix_offset = offset;
                position.cursor.reset();
                position.detail_scroll = 0;
                self.work.rebuild();
            }
            Command::Design(mode) => self.design_matrix(mode)?,
            Command::RetireMatrix(key) => self.retire_matrix(key)?,
            Command::Review(subject) => self.open_review(subject)?,
            Command::Target(id) => self.work.switch(Some(id)).map_err(anyhow::Error::msg)?,
            Command::NewTarget => self.edit(Purpose::NewTarget, draft::target_form(None)),
            Command::EditTarget => {
                let target = &self.detail()?.target;
                if target.archived {
                    let body = UpdateTarget {
                        revision: target.revision,
                        name: target.name.clone(),
                        source: target.source.clone(),
                        source_revision: target.source_revision.clone(),
                        description: target.description.clone(),
                        archived: false,
                    };
                    self.confirm(
                        "Restore Target",
                        format!("Restore {} from archive?", target.name),
                        Change::Update(body),
                    );
                } else {
                    self.edit(Purpose::UpdateTarget, draft::target_form(Some(target)));
                }
            }
            Command::Member(id) => {
                let member = id.and_then(|id| self.work.store.members.iter().find(|m| m.id == id));
                let mut fields = vec![];
                if member.is_none() {
                    fields.push(Entry::new("id", "Principal UUID", Kind::Text).required());
                }
                fields.push(Entry::new("access", "Access", Kind::choices(Access::ALL)));
                let label = member.map_or_else(
                    || "Grant access".to_owned(),
                    |m| format!("Access · {}", m.name),
                );
                self.edit(Purpose::Member,Form::new(label,json!({
                    "id":id.map(|id|id.to_string()).unwrap_or_default(), "access":member.map_or(Access::Viewer,|m|m.access)
                }),fields));
            }
            Command::Revoke(id) => self.confirm(
                "Revoke Target access",
                format!("Remove access for principal {id}?"),
                Change::Membership(id, ChangeMembership { access: None }),
            ),
            Command::Add(Section::Cases, seed) => {
                let (draft, form) = Draft::item(self.detail()?, Section::Cases, None, seed, false)?;
                self.edit(
                    Purpose::Case(Arc::new(draft)),
                    form.submit_label("First step"),
                );
            }
            Command::Step(case, step) => {
                let editor = StepDraft::existing(self.detail()?, &case, step.as_deref())?;
                let select = editor.select();
                self.edit(Purpose::ChooseTask(Arc::new(editor)), select);
            }
            Command::RemoveStep(case, step) => {
                let editor = StepDraft::existing(self.detail()?, &case, Some(&step))?;
                let body = editor.save(None)?;
                self.confirm(
                    editor.title("Remove step"),
                    format!(
                        "Remove step {step} from test case {case} at r{}?",
                        body.revision
                    ),
                    Change::Definition(Box::new(body)),
                );
            }
            Command::Add(section, seed) => {
                self.draft(Draft::item(self.detail()?, section, None, seed, false)?)
            }
            Command::Edit(section, key, raw) => {
                self.draft(Draft::item(self.detail()?, section, Some(&key), None, raw)?)
            }
            Command::Remove(section, key) => {
                let body = Draft::remove(self.detail()?, section, &key)?;
                let related = self
                    .work
                    .store
                    .history
                    .active()
                    .filter(|s| match section {
                        Section::Hosts => s.scope.host == key || s.hosts.contains(&key),
                        Section::Cases => s.cases.contains(&key),
                        Section::Campaigns => s.scope.campaign == key,
                        _ => true,
                    })
                    .count();
                let text = format!(
                    "Remove {} {key} from revision {}?\n\n{related} active or stopped runs may refer to this entry. Existing plans keep their definitions. The server checks remaining references.\n\nFor Agents, disabling the instance preserves its identity.",
                    section.label(),
                    body.revision
                );
                self.confirm(
                    "Remove working entry",
                    text,
                    Change::Definition(Box::new(body)),
                );
            }
            Command::Duplicate(section, key) => {
                let mut seed = section
                    .find(&self.detail()?.definition, &key)
                    .context("Entry unavailable")?;
                seed["key"] = json!("");
                if let Some(title) = seed.get("name").and_then(Value::as_str) {
                    seed["name"] = json!(format!("{title} copy"));
                }
                if section == Section::Programs {
                    seed["active"] = json!(false);
                    seed["parent"] = json!(key);
                }
                if section == Section::Hosts {
                    seed["binding"] = json!("");
                }
                self.draft(Draft::item(
                    self.detail()?,
                    section,
                    None,
                    Some(seed),
                    false,
                )?);
            }
            Command::Definition(revision) => {
                let detail = self.detail()?;
                let initial = if let Some(revision) = revision {
                    &self
                        .work
                        .store
                        .historical
                        .as_ref()
                        .filter(|(n, _)| *n == revision)
                        .context("Reopen this revision")?
                        .1
                } else {
                    &detail.definition
                };
                self.draft(Draft::whole(detail, initial)?);
            }
            Command::CloneProgram(key) => {
                let role = self
                    .work
                    .session
                    .catalog
                    .roles
                    .iter()
                    .find(|r| r.key == key)
                    .context("Program missing from this release")?;
                self.draft(Draft::clone_program(self.detail()?, role)?);
            }
            Command::Probe(host) => self
                .work
                .queue
                .write(Change::Probe(ProbeRequest { host }))
                .map_err(anyhow::Error::msg)?,
            Command::Scope(scope) => self.edit(Purpose::Scope, draft::scope_form(&scope)),
            Command::Preview(scope) => self.work.preview(*scope).map_err(anyhow::Error::msg)?,
            Command::Start => {
                let plan = self
                    .work
                    .store
                    .launchable()
                    .context("Preview the current scope again before launching")?;
                let target = &self.detail()?.target;
                let message = format!(
                    "{} · {}\nWorking r{} · {}\n{}{}\n\nDigest  {}\n\nThe accepted plan will be frozen. Eligible jobs enter scheduling immediately.",
                    target.name,
                    views::source_revision(&plan.source_revision),
                    plan.revision,
                    views::quantity(plan.assignments.len(), "job"),
                    crate::scope::description(plan),
                    views::json(&plan.scope),
                    plan.digest
                );
                self.confirm(
                    "Start this run?",
                    message,
                    Change::Start(StartRun {
                        scope: plan.scope.clone(),
                        digest: plan.digest.clone(),
                    }),
                );
            }
            Command::Control(run_id, job_id, command) => {
                let run = self.work.store.run(run_id).context("Run unavailable")?;
                let scope = if let Some(id) = job_id {
                    format!("Job  {id}")
                } else {
                    "Entire run, including all eligible jobs".into()
                };
                let slice = crate::scope::label(&run.plan).map_or_else(String::new, |s| {
                    if job_id.is_some()
                        && matches!(command, CommandKind::Retry | CommandKind::Rerun)
                    {
                        format!(
                            "Source · {s}\nOnly this job and its original prerequisites will run.\n"
                        )
                    } else {
                        format!("{s}\n")
                    }
                });
                let consequence = match command {
                    CommandKind::Start | CommandKind::Resume => {
                        "The Executor rechecks eligibility before continuing."
                    }
                    CommandKind::Stop => "Work stops at a safe boundary and can resume.",
                    CommandKind::Abort => {
                        "Aborted work cannot resume. The Executor accounts for interruption and cleanup."
                    }
                    CommandKind::Retry | CommandKind::Rerun => {
                        "Start a linked run with the selected work and required dependencies. Preserve the original outcome."
                    }
                };
                self.confirm(
                    format!("Confirm {command}"),
                    format!(
                        "Run  {run_id} · v{}\n{slice}{scope}\n\n{consequence}",
                        run.revision
                    ),
                    Change::Control(
                        run_id,
                        Control {
                            revision: run.revision,
                            job_id,
                            command,
                        },
                    ),
                );
            }
            Command::ExportReport(id, format) => {
                self.export(Purpose::ExportReport(id, format), "Save report")
            }
            Command::ExportArtifact(run, file) => {
                self.export(Purpose::ExportArtifact(run, file), "Save evidence")
            }
            Command::MoreRuns => {
                let before = self
                    .work
                    .store
                    .history
                    .before
                    .context("Entire run history loaded")?;
                self.work.queue.read(Fetch::MoreRuns(before));
            }
            Command::FindRun => self.edit(
                Purpose::FindRun,
                Form::new(
                    "Open a run in this Target",
                    json!(""),
                    vec![Entry::new("", "Run UUID", Kind::Text).required().help(
                        "Paste the full run ID, including any history outside the current page.",
                    )],
                )
                .submit_label("Open"),
            ),
            Command::Follow | Command::Older | Command::Newer => {
                let feed = self.work.store.logs.as_mut().context("Open logs first")?;
                if matches!(command, Command::Follow) {
                    feed.follow = !feed.follow;
                    if feed.follow {
                        self.work.queue.read(Fetch::Logs(feed.scope, feed.after));
                    }
                } else if feed.page(matches!(command, Command::Older)) {
                    self.work.route.position.cursor.reset();
                    self.work.queue.read(Fetch::Logs(feed.scope, feed.after));
                }
                self.work.rebuild();
            }
            Command::Chat(agent) => self.work.show_chat(Some(agent)),
            Command::ChooseAgent => self.work.choose_agent(),
            Command::Compose(agent, prefill) => {
                let record = self
                    .detail()?
                    .definition
                    .agents
                    .iter()
                    .find(|a| a.key == agent && !a.disabled)
                    .context("Configure or enable this Agent first")?;
                let title = format!(
                    "{} · {} · {} · {}",
                    record.key, record.provider, record.model, record.effort
                );
                if let Some((view, mut form)) = self.work.chat.drafts.remove(&agent) {
                    if !prefill.is_empty() {
                        form.error(
                            "Resumed your draft. Finish or discard it before starting another.",
                        );
                    }
                    self.work.show_chat(Some(agent.clone()));
                    self.edit(Purpose::Chat(agent, view), form);
                    return Ok(());
                }
                let help = match prefill.trim() {
                    "/iterate" => "Optional goal. Use a fixture safe to run twice.",
                    "/approve behavior" => "Choose a kind and key. Add @REVISION to pin the entry.",
                    first if first.starts_with("/approve ") => {
                        "Review this key and revision. Approval preserves bindings and activation."
                    }
                    _ => "F4 shows the selection. Confirm changes before sending.",
                };
                let mut form = Form::new(
                    title,
                    json!(""),
                    vec![
                        Entry::new("", "Message", Kind::Multiline)
                            .required()
                            .help(help),
                    ],
                )
                .submit_label("Send");
                if !prefill.is_empty() {
                    form.paste(&prefill);
                }
                self.work.show_chat(Some(agent.clone()));
                self.edit(Purpose::Chat(agent, Box::new(self.chat_view()?)), form);
            }
            Command::Interrupt(agent) => {
                let active = self
                    .work
                    .store
                    .messages
                    .get(&agent)
                    .is_some_and(|messages| {
                        messages.iter().any(|m| {
                            matches!(m.status, MessageStatus::Queued | MessageStatus::Running)
                        })
                    });
                ensure!(active, "This Agent has no active turn");
                self.confirm(
                    "Interrupt Agent",
                    format!("Interrupt the current turn for {agent}?\n\nAccepted runs continue. Use run or job controls to stop them."),
                    Change::Interrupt(agent),
                );
            }
            Command::Model(agent, provider, model, effort) => {
                let detail = self.detail()?;
                let (draft, _) = Draft::item(detail, Section::Agents, Some(&agent), None, false)?;
                let mut value = Section::Agents
                    .find(&detail.definition, &agent)
                    .context("Agent missing")?;
                value["provider"] = json!(provider);
                value["model"] = json!(model);
                value["effort"] = json!(effort);
                let body = draft.save(value)?;
                self.confirm("Change Agent settings",
                    format!("Agent  {agent}\nProvider  {provider}\nModel  {model}\nEffort  {effort}\n\nSubsequent turns use these settings."),
                    Change::Definition(Box::new(body)));
            }
            Command::Decide(id, command) => {
                let incident = self
                    .work
                    .store
                    .incidents
                    .iter()
                    .find(|item| item.id == id)
                    .context("Incident unavailable")?
                    .clone();
                let (help, required) = incident_note(command);
                let mut field = Entry::new("", "Note", Kind::Multiline).help(help);
                if required {
                    field = field.required();
                }
                let title = format!("{command} · {} · r{}", incident.title, incident.revision);
                self.edit(
                    Purpose::Incident(Box::new(incident), command),
                    Form::new(title, json!(""), vec![field]).submit_label("Review"),
                );
            }
            Command::Inspect => {
                self.work.move_focus(KeyCode::Char('i'));
            }
        }
        Ok(())
    }

    pub(super) fn submit(&mut self, purpose: &Purpose, value: Value) -> Result<()> {
        let text = || value.as_str().context("Expected a text value");
        let change = match purpose {
            Purpose::Login => {
                self.client = Some(Client::new(&self.server, text()?)?);
                self.work.refresh();
                return Ok(());
            }
            Purpose::Search => {
                let position = if self.work.chat.focused {
                    &mut self.work.chat.position
                } else {
                    &mut self.work.route.position
                };
                position.search(text()?.trim().into());
                self.work.rebuild();
                return Ok(());
            }
            Purpose::NewTarget => Change::Create(serde_json::from_value(value)?),
            Purpose::Review(subject) => return self.confirm_review(subject, value),
            Purpose::UpdateTarget => {
                let target: UpdateTarget = serde_json::from_value(value)?;
                if target.archived {
                    self.confirm(
                        "Archive Target",
                        format!("Archive {}? This Target becomes read-only.", target.name),
                        Change::Update(target),
                    );
                    return Ok(());
                }
                Change::Update(target)
            }
            Purpose::Draft(draft) => Change::Definition(Box::new(draft.save(value)?)),
            Purpose::BulkTick(revision) => return self.confirm_bulk(*revision, value),
            Purpose::SetIntent(revision) => self.set_intent(*revision, text()?)?,
            Purpose::Design(revision, mode) => return self.confirm_design(*revision, mode, value),
            Purpose::RetireMatrix(revision, key) => {
                return self.confirm_retirement(*revision, key, value["disable"] == true);
            }
            Purpose::Case(draft) => {
                let step = StepDraft::first(draft.clone(), serde_json::from_value(value)?);
                let form = step.select();
                self.edit(Purpose::ChooseTask(Arc::new(step)), form);
                return Ok(());
            }
            Purpose::ChooseTask(step) => {
                self.edit(Purpose::Step(step.clone()), step.form(text()?)?);
                return Ok(());
            }
            Purpose::Step(step) => {
                Change::Definition(Box::new(step.save(Some(serde_json::from_value(value)?))?))
            }
            Purpose::Member => {
                let id = Uuid::parse_str(
                    value["id"]
                        .as_str()
                        .context("Expected principal UUID")?
                        .trim(),
                )?;
                let access: Access = serde_json::from_value(value["access"].clone())?;
                self.confirm(
                    "Grant Target access",
                    format!("Set access to {access} for principal {id}?"),
                    Change::Membership(
                        id,
                        ChangeMembership {
                            access: Some(access),
                        },
                    ),
                );
                return Ok(());
            }
            Purpose::Scope => {
                self.work
                    .preview(crate::scope::from_form(value)?)
                    .map_err(anyhow::Error::msg)?;
                return Ok(());
            }
            Purpose::FindRun => {
                let id = Uuid::parse_str(text()?.trim()).context("Enter the full run UUID")?;
                self.work.queue.read(Fetch::FindRun(id));
                return Ok(());
            }
            Purpose::Chat(agent, view) => {
                let content = text()?.trim();
                let (body, preview) = self.chat_request(agent, content, view)?;
                if let Some(description) = preview {
                    self.confirm("Apply this change?", description, Change::Message(body));
                    return Ok(());
                }
                let mut words = content.split_whitespace();
                let command = words.next();
                let effect = match command {
                    Some("/iterate") => {
                        "The Coordinator can change the Target, launch tests, inspect evidence, add deterministic assertions and repeat the same steps once. Use fixtures safe to run twice. Interrupting the Agent leaves accepted runs active."
                    }
                    Some("/run") => "The Coordinator can change the Target and launch tests once.",
                    Some("/discover" | "/edit") => "This instruction can change the Target.",
                    Some("/approve") => {
                        "The Coordinator can endorse this entry without a model call. Approval preserves bindings and activation."
                    }
                    _ => "",
                };
                if !effect.is_empty() {
                    ensure!(
                        command == Some("/iterate") || words.next().is_some(),
                        "Describe the requested operation first"
                    );
                    self.confirm(
                        "Send an instruction",
                        format!("Agent  {agent}\n\n{effect}\n\n{content}"),
                        Change::Message(body),
                    );
                    return Ok(());
                }
                Change::Message(body)
            }
            Purpose::Incident(incident, command) => {
                let note = text()?.trim().to_owned();
                let message = format!(
                    "Incident  {} · r{}\n{}\n\nProposal\n{}\n\nDecision note\n{note}\n\n{}",
                    incident.id,
                    incident.revision,
                    incident.title,
                    incident.proposal,
                    incident_note(*command).0
                );
                self.confirm(
                    format!("Confirm {command}"),
                    message,
                    Change::Incident(
                        incident.id,
                        IncidentAction {
                            revision: incident.revision,
                            command: *command,
                            note,
                        },
                    ),
                );
                return Ok(());
            }
            Purpose::ExportReport(run, format) => {
                let (_, _, report) = self
                    .work
                    .store
                    .report
                    .as_ref()
                    .filter(|(id, mode, _)| id == run && mode == format)
                    .context("Open this report again")?;
                save_export(text()?, report.as_bytes())?;
                self.work
                    .notify(Tone::Good, format!("Exported report to {}.", text()?));
                return Ok(());
            }
            Purpose::ExportArtifact(run, file) => {
                ensure!(
                    !self.work.queue.downloading(),
                    "Wait for the current artifact download"
                );
                self.work
                    .queue
                    .read(Fetch::Artifact(*run, *file, PathBuf::from(text()?)));
                return Ok(());
            }
        };
        self.work.queue.write(change).map_err(anyhow::Error::msg)
    }
}
