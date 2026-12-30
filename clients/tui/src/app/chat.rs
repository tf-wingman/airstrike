//! Pin the workspace selection when a message starts. Only structural fields
//! go to chat, never screen text, log output or unsaved form contents.
use super::*;
use crate::{draft::Section, state::Matrix};
use airstrike_model::{ChatAction, ChatView, Definition, SendMessage, digest};
use anyhow::{Context, Result};

pub(super) fn page_label(key: &str) -> &str {
    match key {
        "results" => "Results",
        "settings" => "Settings",
        _ => Workspace::ALL
            .into_iter()
            .find(|ws| ws.page_key() == key)
            .map(Workspace::label)
            .unwrap_or(key),
    }
}

pub(super) fn context_label(view: &ChatView) -> String {
    let mut parts = vec![format!("r{}", view.revision)];
    if view.dirty || view.run_id.is_some() {
        parts.push("Read-only".into());
    }
    parts.push(match view.kind.as_str() {
        "" => page_label(&view.page).into(),
        "case" => format!("test case {}", view.key),
        "row" => format!("configuration in {}", view.key),
        _ => format!("{} {}", view.kind, view.key),
    });
    if view.kind == "cell" {
        parts.push(format!(
            "{} · {}",
            view.column,
            airstrike_sdk::intent_label(view.from)
        ));
    }
    if matches!(view.kind.as_str(), "row" | "cell") {
        parts.push(crate::views::labels(&view.config));
    }
    if let Some(enabled) = view.enabled {
        parts.push(if enabled { "On" } else { "Off" }.into());
    }
    if let Some(run) = view.run_id
        && view.kind != "run"
    {
        parts.push(format!("run {run}"));
    }
    sheet::inline(&parts.join(" · "))
}

fn page_name(page: &Page) -> &'static str {
    match page {
        Page::Revisions | Page::Revision(_) | Page::Members => "settings",
        Page::Report(..) | Page::Replay(_) | Page::Calibration(_) | Page::ReferenceHistory(_) => {
            "results"
        }
        _ => page.workspace().page_key(),
    }
}

fn inventory(view: &mut ChatView, def: &Definition, section: Section, key: &str) {
    let enabled = match section {
        Section::Hosts => def.hosts.iter().find(|h| h.key == key).map(|h| !h.disabled),
        Section::Resources => def
            .resources
            .iter()
            .find(|r| r.key == key)
            .map(|r| !r.disabled),
        Section::Cases => def.cases.iter().find(|c| c.key == key).map(|c| !c.disabled),
        Section::Agents => def
            .agents
            .iter()
            .find(|a| a.key == key)
            .map(|a| !a.disabled),
        Section::Programs => def.programs.iter().find(|p| p.key == key).map(|p| p.active),
        Section::Campaigns => def
            .campaigns
            .iter()
            .find(|c| c.key == key)
            .map(|c| !c.retired),
        _ => None,
    };
    if enabled.is_some() {
        view.key = key.into();
        view.kind = section.protocol_kind().into();
        view.enabled = enabled;
    }
}

impl App {
    pub(super) fn chat_request(
        &self,
        agent: &str,
        content: &str,
        selection: &ChatView,
    ) -> Result<(SendMessage, Option<String>)> {
        let mut view = selection.clone();
        let action = if ChatAction::from_request(content).is_some() {
            // Broaden from a cell only when the user explicitly names its row.
            if view.kind == "cell"
                && ChatAction::for_view(content, "cell").is_none()
                && ChatAction::for_view(content, "row").is_some()
            {
                view.kind = "row".into();
                view.column.clear();
                view.from = None;
            }
            Some(
                ChatAction::for_view(content, &view.kind)
                    .context("Select the requested control in the workspace and compose again.")?,
            )
        } else {
            None
        };
        let body = SendMessage {
            agent: agent.into(),
            content: content.into(),
            view: Some(view),
            action,
        };
        let preview = self.check_chat(&body).map_err(anyhow::Error::msg)?;
        Ok((body, preview))
    }

    /// Recheck a paused draft and any confirmed request after a background refresh.
    pub(super) fn check_chat(&self, body: &SendMessage) -> Result<Option<String>, &'static str> {
        let detail = self
            .work
            .store
            .detail
            .as_ref()
            .ok_or("Open a Target first.")?;
        let view = body.view.as_ref().ok_or("Select a workspace first.")?;
        if view.target_id != detail.target.id || view.revision != detail.target.revision {
            return Err("The Target changed. Select the item again and start a new message.");
        }
        let Some(action) = body.action else {
            return Ok(None);
        };
        let effect = airstrike_sdk::control_preview(detail, &body.agent, view, action)?;
        Ok(Some(format!(
            "{effect}\n\n{}\nTarget  {}\nCoordinator  {}\n\n{}",
            context_label(view),
            sheet::inline(&detail.target.name),
            body.agent,
            body.content
        )))
    }

    pub(super) fn chat_context(&self) -> Option<&ChatView> {
        match &self.dialog.as_ref()?.purpose {
            Purpose::Chat(_, view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn chat_view(&self) -> Result<ChatView> {
        let detail = self.detail()?;
        let page = &self.work.route.page;
        let pos = &self.work.route.position;
        let row = self.work.sheet.selected(&pos.cursor);
        let id = row.map(|r| r.id.as_str());
        let mut view = ChatView {
            target_id: detail.target.id,
            revision: detail.target.revision,
            page: page_name(page).into(),
            run_id: page.run_id(),
            dirty: matches!(
                page,
                Page::Revision(_)
                    | Page::Plan(None)
                    | Page::Grid(Matrix::Preview)
                    | Page::Configuration(Matrix::Preview, _)
                    | Page::Cell(Matrix::Preview, _)
            ),
            ..Default::default()
        };
        let def = &detail.definition;
        match page {
            Page::Collection(section) => {
                // Synthetic rows (catalog entries, Agent roles) have no record binding.
                if let Some(key) = row.and_then(|r| {
                    r.actions.iter().find_map(|button| match &button.action {
                        Command::Edit(s, key, _) if s == section => Some(key),
                        _ => None,
                    })
                }) {
                    inventory(&mut view, def, *section, key);
                }
            }
            Page::Detail(section, key) => inventory(&mut view, def, *section, key),
            Page::Models(Some(key)) => inventory(&mut view, def, Section::Agents, key),
            Page::Matrix(source) => self.matrix_view(&mut view, *source, id, None, None),
            Page::Spec(source, key) => {
                self.matrix_view(&mut view, *source, Some(key), id, pos.column.as_deref())
            }
            Page::SpecCell(source, key, row, column) => {
                self.matrix_view(&mut view, *source, Some(key), Some(row), Some(column))
            }
            Page::Incidents => {
                if let Some(incident) = id.and_then(|s| s.parse::<Uuid>().ok()) {
                    view.kind = "incident".into();
                    view.key = incident.to_string();
                }
            }
            Page::Incident(incident) => {
                view.kind = "incident".into();
                view.key = incident.to_string();
            }
            Page::Runs => view.run_id = id.and_then(|s| s.parse().ok()),
            Page::Run(run) => {
                view.job_id = row.and_then(|r| {
                    r.actions.iter().find_map(|button| match &button.action {
                        Command::Go(Page::Job(id, job)) if id == run => Some(*job),
                        _ => None,
                    })
                });
            }
            Page::Job(_, job) | Page::Attempt(_, job, _) => view.job_id = Some(*job),
            Page::Logs(scope) => view.job_id = scope.job,
            _ => {}
        }
        if let Some(run) = view.run_id
            && view.kind.is_empty()
        {
            view.kind = if view.job_id.is_some() { "job" } else { "run" }.into();
            view.key = view.job_id.unwrap_or(run).to_string();
        }
        Ok(view)
    }

    fn matrix_view(
        &self,
        view: &mut ChatView,
        source: Matrix,
        key: Option<&str>,
        row: Option<&str>,
        column: Option<&str>,
    ) {
        view.dirty = source == Matrix::Preview;
        let def = match source {
            Matrix::Working => self.work.store.detail.as_ref().map(|d| &d.definition),
            _ => self.work.store.plan(source).map(|p| &p.definition),
        };
        let Some(matrix) =
            def.and_then(|d| d.matrices.iter().find(|m| Some(m.key.as_str()) == key))
        else {
            return;
        };
        view.kind = "matrix".into();
        view.key = matrix.key.clone();
        let Some(row) = row.and_then(|id| matrix.variants.iter().find(|v| digest(&v.config) == id))
        else {
            return;
        };
        if let Some(column) = column {
            if !matrix.columns.iter().any(|c| c == column) {
                return;
            }
            view.kind = "cell".into();
            view.column = column.into();
            view.from = row.cells.get(column).copied();
        } else {
            view.kind = "row".into();
        }
        view.config = row.config.clone();
    }
}
