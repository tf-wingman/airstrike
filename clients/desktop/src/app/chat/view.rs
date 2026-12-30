//! Send the application's stable selection instead of sampling rendered labels,
//! editor fields, Agent instructions, host notes or potentially sensitive logs.
use super::*;

impl Page {
    fn chat_key(self) -> &'static str {
        match self {
            Page::Overview => "overview",
            Page::Hosts => "hosts",
            Page::Matrix => "matrix",
            Page::Cases => "cases",
            Page::Campaigns => "campaigns",
            Page::Plan => "plan",
            Page::Runs => "runs",
            Page::Results => "results",
            Page::Incidents => "incidents",
            Page::Agents => "agents",
            Page::Programs => "programs",
            Page::Settings => "settings",
        }
    }
}

fn page_title(key: &str) -> &str {
    navigation::GROUPS
        .iter()
        .flat_map(|(_, pages)| pages.iter().copied())
        .chain([Page::Plan])
        .find(|p| p.chat_key() == key)
        .map_or(key, |page| page.title())
}

impl Workspace {
    pub(in crate::app) fn chat_view(&self, current: &TargetDetail) -> ChatView {
        let mut view = ChatView {
            target_id: current.target.id,
            revision: current.target.revision,
            page: self.page.chat_key().into(),
            dirty: self.editor.is_some() || self.matrix.pending(),
            ..Default::default()
        };
        let def = &current.definition;
        let run =
            self.execution.run.as_deref().filter(|r| {
                r.target_id == current.target.id && self.execution.selected == Some(r.id)
            });
        match self.page {
            Page::Matrix => self.matrix.describe(&mut view, def, run),
            Page::Hosts => {
                if let Some(host) = self.inventory.visible_host(def) {
                    item(&mut view, "host", &host.key, !host.disabled);
                }
            }
            Page::Cases => {
                if let Some(case) = def.cases.iter().find(|c| c.key == self.library.case) {
                    item(&mut view, "case", &case.key, !case.disabled);
                }
            }
            Page::Campaigns => {
                if let Some(campaign) = def
                    .campaigns
                    .iter()
                    .find(|c| c.key == self.library.campaign)
                {
                    item(&mut view, "campaign", &campaign.key, !campaign.retired);
                }
            }
            Page::Results | Page::Runs => {
                if let Some(run) = run {
                    view.run_id = Some(run.id);
                    if self.page == Page::Runs {
                        view.job_id = self
                            .execution
                            .job
                            .filter(|id| run.jobs.iter().any(|j| j.id == *id));
                    }
                }
            }
            Page::Incidents => {
                if let Some(entry) = self.incidents.visible_incident() {
                    view.key = entry.id.to_string();
                    view.kind = "incident".into();
                    view.run_id = Some(entry.run_id);
                    view.job_id = entry.job_id;
                }
            }
            _ => {}
        }
        view
    }
}

fn item(view: &mut ChatView, kind: &str, key: &str, enabled: bool) {
    view.kind = kind.into();
    view.key = key.into();
    view.enabled = Some(enabled);
}

impl Session {
    pub(in crate::app) fn ask_about(&mut self, view: ChatView) {
        self.work.chat.after_pick = true;
        if self.selected != Some(view.target_id) || !self.ask_coordinator(None) {
            return;
        }
        let chat = &mut self.work.chat;
        let draft = chat.drafts.entry(chat.agent.clone()).or_default();
        if !draft.context.is_empty() || draft.text.split_whitespace().next() == Some("/approve") {
            self.notice = Some(
                "Finish or clear the existing draft before attaching another selection.".into(),
            );
            return;
        }
        draft.pinned = Some(view);
    }

    pub(in crate::app) fn ask_about_item(
        &mut self,
        current: &TargetDetail,
        kind: &str,
        key: &str,
        enabled: bool,
    ) {
        let mut view = self.work.chat_view(current);
        item(&mut view, kind, key, enabled);
        self.ask_about(view);
    }
}

impl Composer {
    fn preview(
        &self,
        current: &TargetDetail,
        agent: &Agent,
        view: &ChatView,
        here: &ChatView,
    ) -> Result<(ChatAction, String), &'static str> {
        if !self.context.is_empty() {
            return Err("Detach the text reference and select the control first.");
        }
        let action = ChatAction::for_view(&self.text, &view.kind)
            .ok_or("Select the matching item. In a matrix, use Select for chat.")?;
        if here.dirty {
            return Err("Save or discard pending changes before editing in chat.");
        }
        let visible = match view.kind.as_str() {
            "agent" | "program" | "resource" => here.kind.is_empty(),
            "cell" | "row" => here.kind == "matrix" && here.key == view.key,
            _ => false,
        };
        if here != view && (!visible || here.page != view.page || here.run_id != view.run_id) {
            return Err("Return to the selected item or choose a new one.");
        }
        let preview = airstrike_sdk::control_preview(current, &agent.key, view, action)?;
        Ok((action, preview))
    }

    pub(super) fn for_view(
        &self,
        current: &TargetDetail,
        agent: &Agent,
        view: &ChatView,
        here: &ChatView,
    ) -> Intent {
        let mut intent = self.intent(agent.role);
        // Match only the complete human request. The view and any other
        // attachments can never request a change or trigger a keyboard send.
        if ChatAction::from_request(&self.text).is_some() {
            intent.label = "Apply change";
            intent.shortcut = false;
            match self.preview(current, agent, view, here) {
                Ok((action, preview)) => {
                    intent.action = Some(action);
                    intent.hint = preview;
                }
                Err(reason) => intent.denial = Some(reason),
            }
        } else if view.target_id != current.target.id || view.revision != current.target.revision {
            intent.denial = Some("The selection changed. Use current view or select again.");
        }
        intent
    }

    pub(super) fn show_view(&mut self, ui: &mut Ui, here: &ChatView) -> ChatView {
        let mut view = self.pinned.as_ref().unwrap_or(here).clone();
        view.dirty |= here.dirty;
        let mut label = format!("{} · r{}", page_title(&view.page), view.revision);
        if view.kind == view.page {
            label.push_str(&format!(" · {}", view.key));
        } else if !view.kind.is_empty() {
            let kind = if view.kind == "case" {
                "test case"
            } else {
                &view.kind
            };
            label.push_str(&format!(" · {kind} {}", view.key));
        }
        if let Some(on) = view.enabled {
            label.push_str(if on { " · On" } else { " · Off" });
        }
        if let Some(id) = view.run_id {
            label.push_str(&format!(" · Run {}", short(id)));
        }
        if let Some(id) = view.job_id {
            label.push_str(&format!(" · Job {}", short(id)));
        }
        if view.dirty {
            label.push_str(" · Unsaved changes");
        }
        if !view.column.is_empty() {
            label.push_str(&format!(
                "\n{} · {}",
                crate::inputs::column_reference(&view.column),
                airstrike_sdk::intent_label(view.from)
            ));
        }
        if !view.config.is_empty() {
            label.push_str(&format!(
                "\n{}",
                super::super::plan::configuration(&view.config)
            ));
        }
        ui.colored_label(ui.visuals().hyperlink_color, display_text(&label));
        if self.pinned.is_some() && ui.small_button("Use current view").clicked() {
            self.pinned = None;
            return here.clone();
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{click, exchange};
    use serde_json::json;
    use tokio::net::TcpListener;

    fn selected_cell() -> (TargetDetail, ChatView) {
        let detail: TargetDetail = serde_json::from_value(json!({
            "target":{"id":Uuid::new_v4(), "revision":13, "access":"owner"},
            "definition":{
                "agents":[{"key":"guide", "role":"coordinator"}, {"key":"review","role":"analyst"}],
                "actions":[{"key":"save", "name":"Save PDF"}],
                "matrices":[{"key":"basic","dimensions":["os","format"],"columns":["action:save"],
                    "variants":[{"config":{"os":"windows","format":"pdf"},"cells":{"action:save":"off"}}]}]
            }
        })).unwrap();
        let view = ChatView {
            target_id: detail.target.id,
            revision: 13,
            page: "matrix".into(),
            key: "basic".into(),
            kind: "cell".into(),
            column: "action:save".into(),
            config: detail.definition.matrices[0].variants[0].config.clone(),
            from: Some(CellIntent::Off),
            ..Default::default()
        };
        (detail, view)
    }

    #[test]
    fn only_a_direct_request_for_a_current_control_can_offer_a_change() {
        let (detail, view) = selected_cell();
        let agent = &detail.definition.agents[0];
        let mut draft = Composer {
            text: "Turn on this button in this matrix".into(),
            ..Default::default()
        };
        let intent = draft.for_view(&detail, agent, &view, &view);
        assert_eq!(intent.action, Some(ChatAction::Enable));
        assert!(intent.denial.is_none() && !intent.shortcut);
        assert!(intent.hint.contains("Tick this cell"));
        for changed in [
            ChatView {
                page: "cases".into(),
                ..view.clone()
            },
            ChatView {
                dirty: true,
                ..view.clone()
            },
            ChatView {
                run_id: Some(Uuid::new_v4()),
                ..view.clone()
            },
            ChatView {
                revision: 12,
                ..view.clone()
            },
            ChatView {
                column: "action:open".into(),
                ..view.clone()
            },
        ] {
            let intent = draft.for_view(&detail, agent, &view, &changed);
            assert!(intent.denial.is_some() && intent.action.is_none());
            let intent = draft.for_view(&detail, agent, &changed, &changed);
            assert!(intent.denial.is_some() && intent.action.is_none());
        }
        let other = &detail.definition.agents[1];
        assert!(
            draft
                .for_view(&detail, other, &view, &view)
                .denial
                .is_some()
        );
        draft.text = "/edit disable this host".into();
        assert!(
            draft
                .for_view(&detail, agent, &view, &view)
                .denial
                .is_some()
        );
        draft.context = "Turn this on".into();
        draft.text = "What does this button do?".into();
        let intent = draft.for_view(&detail, agent, &view, &view);
        assert!(intent.shortcut && intent.action.is_none() && intent.denial.is_none());
        draft.text = "Turn this off".into();
        assert!(
            draft
                .for_view(&detail, agent, &view, &view)
                .denial
                .is_some()
        );
    }

    #[tokio::test]
    async fn applying_a_change_submits_the_reviewed_cell_and_user_request_together() {
        let ctx = Context::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            "test-only",
        )
        .unwrap();
        let mut app = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
        let (current, view) = selected_cell();
        app.selected = Some(current.target.id);
        app.work.detail = Some(Arc::new(current.clone()));
        app.work.page = Page::Matrix;
        app.work.matrix.select_table("basic".into());
        app.work.chat.agent = "guide".into();
        let text = "Turn on this button in this matrix";
        let draft = app.work.chat.drafts.entry("guide".into()).or_default();
        draft.text = text.into();
        draft.pinned = Some(view.clone());
        click(&ctx, "Apply change", |ui| app.chat(ui, &current));
        let receipt = Message {
            agent: "guide".into(),
            target_id: current.target.id,
            ..Default::default()
        };
        exchange(
            &mut app,
            &listener,
            &format!("POST /api/v1/targets/{}/messages", current.target.id),
            Some(json!({"agent":"guide","content":text,"action":"enable","view":view})),
            &receipt,
        )
        .await;
        assert!(app.work.chat.drafts["guide"].text.is_empty());
        assert!(app.work.chat.drafts["guide"].pinned.is_none());
    }

    #[test]
    fn the_matrix_and_action_preview_fit_beside_each_other_at_minimum_size() {
        let ctx = Context::default();
        let mut appearance = Appearance::read(None, &ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let client = Client::new("http://127.0.0.1:0", "test-only").unwrap();
        let mut app = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
        let (mut current, view) = selected_cell();
        current.definition.agents[0].name = "Coordinator".into();
        current.definition.agents[0].model = "example-model".into();
        let matrix = &mut current.definition.matrices[0];
        // The selected row and column fall outside the default first page.
        for n in 0..10 {
            let mut row = matrix.variants[0].clone();
            row.config.insert("os".into(), format!("platform-{n}"));
            matrix.variants.insert(0, row);
            matrix.columns.insert(0, format!("action:step-{n}"));
        }
        app.selected = Some(current.target.id);
        app.work.detail = Some(Arc::new(current));
        app.work.page = Page::Matrix;
        app.work.matrix.select_table("basic".into());
        app.work.chat.agent = "guide".into();
        app.work.chat.open = true;
        let draft = app.work.chat.drafts.entry("guide".into()).or_default();
        draft.text = "Turn on this button in this matrix".into();
        draft.pinned = Some(view);
        for size in [egui::vec2(850., 580.), egui::vec2(1220., 826.)] {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| app.render(ui, &mut appearance, "Test"),
            );
            frame.textures_delta.clear();
            for label in [
                "Select for chat",
                "windows",
                "Save PDF",
                "Spec Matrices · r13",
                "Tick this cell.",
                "Apply change",
            ] {
                let visible = frame.shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Text(text) if text.galley.text().starts_with(label) => s
                        .clip_rect
                        .contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size())),
                    _ => false,
                });
                assert!(visible, "Missing or clipped {label} at {size:?}");
            }
        }
        // While saving, the table temporarily loses its edit controls and
        // has room for more rows. The receipt then clears the chat draft.
        for saving in [true, false] {
            app.stale = saving;
            if !saving {
                app.work.chat.drafts.clear();
            }
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        if saving {
                            egui::vec2(1220., 710.)
                        } else {
                            egui::vec2(850., 580.)
                        },
                    )),
                    ..Default::default()
                },
                |ui| app.render(ui, &mut appearance, "Test"),
            );
            frame.textures_delta.clear();
            assert!(
                frame.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text() == "windows"
                )),
                "Lost focused row while saving={saving}"
            );
        }
    }

    #[test]
    fn each_workspace_sends_only_its_own_selection_and_no_form_data() {
        let current: TargetDetail = serde_json::from_value(json!({
            "target":{"id":Uuid::new_v4(), "revision":19, "description":"PRIVATE"},
            "definition":{
                "hosts":[{"key":"runner","notes":"PRIVATE"}],
                "cases":[{"key":"smoke","disabled":true,"description":"PRIVATE"}],
                "campaigns":[{"key":"basic","retired":true}]
            }
        }))
        .unwrap();
        let mut work = Workspace::default();
        work.library.case = "smoke".into();
        work.library.campaign = "basic".into();
        work.inventory.host = "runner".into();
        for (page, kind, key, enabled) in [
            (Page::Hosts, "host", "runner", Some(true)),
            (Page::Cases, "case", "smoke", Some(false)),
            (Page::Campaigns, "campaign", "basic", Some(false)),
            (Page::Settings, "", "", None),
        ] {
            work.page = page;
            let view = work.chat_view(&current);
            assert_eq!(view.target_id, current.target.id);
            assert_eq!(view.revision, 19);
            assert!(!serde_json::to_string(&view).unwrap().contains("PRIVATE"));
            assert_eq!(
                (view.kind.as_str(), view.key.as_str(), view.enabled),
                (kind, key, enabled)
            );
        }
    }

    #[test]
    fn a_job_is_only_included_with_its_selected_run() {
        let mut current = TargetDetail::default();
        current.target.id = Uuid::new_v4();
        let job = Job {
            id: Uuid::new_v4(),
            ..Default::default()
        };
        let run = Run {
            id: Uuid::new_v4(),
            target_id: current.target.id,
            jobs: vec![job.clone()],
            ..Default::default()
        };
        let mut work = Workspace {
            page: Page::Runs,
            ..Default::default()
        };
        work.execution.job = Some(job.id);
        work.execution.selected = Some(run.id);
        work.execution.run = Some(Arc::new(run));
        let view = work.chat_view(&current);
        assert_eq!(view.run_id, work.execution.selected);
        assert_eq!(view.job_id, Some(job.id));
        work.page = Page::Results;
        assert!(work.chat_view(&current).job_id.is_none());
        work.page = Page::Runs;
        work.execution.selected = Some(Uuid::new_v4());
        let view = work.chat_view(&current);
        assert!(view.run_id.is_none() && view.job_id.is_none());
    }
}
