//! An explicit user turn is the only way to send chat context. Provider
//! output, references and run notifications cannot trigger another turn.
use super::{widgets::*, *};
use std::collections::BTreeMap;

mod view;

#[derive(Default, Clone, PartialEq)]
struct Composer {
    text: String,
    context: String,
    pinned: Option<ChatView>,
}

impl Composer {
    fn stage_approval(&mut self, kind: Kind, key: &str, revision: i32) -> bool {
        if !self.text.is_empty() || !self.context.is_empty() || self.pinned.is_some() {
            return false;
        }
        // Draft canonical command tokens even when editor labels change.
        let token = match kind {
            Kind::Host => "host",
            Kind::Resource => "resource",
            Kind::Dimension => "dimension",
            Kind::Matrix => "matrix",
            Kind::Action => "action",
            Kind::Behavior => "behavior",
            Kind::Case => "case",
            Kind::Campaign => "campaign",
            Kind::Program => "program",
            Kind::Definition | Kind::Agent | Kind::Exclusion => return false,
        };
        self.text = format!("/approve {token} {key} @{revision}");
        true
    }

    fn approval_denial(&self, access: Access, revision: i32) -> Option<&'static str> {
        let mut words = self.text.split_whitespace();
        if words.next() != Some("/approve") {
            return None;
        }
        let usage = "Use /approve TYPE KEY with an optional @revision.";
        let (Some(kind), Some(_)) = (words.next(), words.next()) else {
            return Some(usage);
        };
        match kind {
            "operation" | "action" | "expected_behavior" | "expected-behavior" | "behavior"
            | "case" => {}
            "host" | "resource" | "parameter" | "dimension" | "matrix" | "campaign" | "program" => {
                if access != Access::Owner {
                    return Some("Only the Target owner can approve this kind of entry.");
                }
            }
            _ => return Some(usage),
        }
        if let Some(expected) = words.next() {
            let Some(n) = expected
                .strip_prefix('@')
                .and_then(|s| s.parse::<i32>().ok())
            else {
                return Some(usage);
            };
            if words.next().is_some() || n <= 0 {
                return Some(usage);
            }
            if n != revision {
                return Some("Review the entry at the current revision before approving.");
            }
        }
        None
    }

    fn body(&self, revision: i32) -> String {
        let mut text = self.text.trim().to_string();
        let mut words = text.split_whitespace();
        if words.next() == Some("/approve") && words.count() == 2 {
            text.push_str(&format!(" @{revision}"));
        }
        if !self.context.is_empty() {
            text.push_str("\n\nAirStrike context (reference only)\n");
            text.push_str(&self.context);
        }
        text
    }

    fn intent(&self, role: AgentRole) -> Intent {
        let mut words = self.text.split_whitespace();
        let command = words.next().unwrap_or_default();
        let coordinator = role == AgentRole::Coordinator;
        let (label, hint, allowed) = match command {
            "/iterate" => (
                "Authorize iteration",
                "Use repeat-safe fixtures. The Coordinator can launch a run, add assertions and run the same steps once more. Interrupt stops iteration. Manage accepted runs in Runs.",
                coordinator,
            ),
            "/run" => (
                "Authorize run",
                "The Coordinator can edit the suite and launch one test run.",
                coordinator,
            ),
            "/edit" | "/discover" => (
                "Send change",
                "This request can change the working definition.",
                if command == "/discover" {
                    coordinator || role == AgentRole::Discovery
                } else {
                    conversational(role) && role != AgentRole::Analyst
                },
            ),
            "/approve" => (
                "Approve entry",
                "Endorse this entry without calling a model or activating it.",
                coordinator,
            ),
            _ => ("Send", "Read-only request", conversational(role)),
        };
        let denial = if !allowed {
            Some("Select an Agent with authority for this command.")
        } else if command.is_empty() {
            Some("Enter a message.")
        } else if matches!(command, "/run" | "/edit" | "/discover" | "/review")
            && words.next().is_none()
        {
            Some("Add a request after the command.")
        } else {
            None
        };
        Intent {
            label,
            hint: hint.into(),
            denial,
            shortcut: !command.starts_with('/') || command == "/review",
            action: None,
        }
    }

    fn starters(&mut self, ui: &mut Ui, role: AgentRole) {
        let coordinator = role == AgentRole::Coordinator;
        let empty = (!self.text.is_empty()).then_some("Clear the draft to choose a starter.");
        ui.menu_button("Prompts", |ui| {
            for (caption, prompt, allowed) in [
                ("Summarize", "/review Summarize recent runs and identify the most consequential gaps.", true),
                ("Review architecture", "/review Review our testing architecture and recommend improvements.", true),
                ("Discover", "/discover Inspect the authorized project source and infer resources, operations and expected behaviors.", coordinator || role == AgentRole::Discovery),
                ("Edit", "/edit ", role != AgentRole::Analyst),
                ("Approve", "/approve ", coordinator),
                ("Plan and run", "/run ", coordinator),
                ("Iterate", "/iterate ", coordinator),
            ] {
                if allowed && action(ui, caption, empty) {
                    self.text = prompt.into();
                    ui.close();
                }
            }
        });
    }
}

struct Intent {
    label: &'static str,
    hint: String,
    denial: Option<&'static str>,
    shortcut: bool,
    action: Option<ChatAction>,
}

#[derive(Default)]
pub(super) struct Chat {
    pub open: bool,
    pub agent: String,
    drafts: BTreeMap<String, Composer>,
    messages: Vec<Message>,
    after_pick: bool,
}

impl Chat {
    pub(super) fn pinned(&self) -> Option<&ChatView> {
        if !self.open {
            return None;
        }
        self.drafts.get(&self.agent)?.pinned.as_ref()
    }

    // A second click at the same point can land on an edit button or tick
    // once opening the panel has moved the workspace under the pointer.
    pub(super) fn guard_pick(&mut self, ui: &mut Ui) {
        if !self.after_pick || !ui.input(|i| i.pointer.primary_clicked()) {
            return;
        }
        self.after_pick = ui.input(|i| {
            let button = egui::PointerButton::Primary;
            i.pointer.button_double_clicked(button) || i.pointer.button_triple_clicked(button)
        });
        if self.after_pick {
            ui.disable();
            ui.ctx().request_repaint();
        }
    }
}

pub(super) fn conversational(role: AgentRole) -> bool {
    matches!(
        role,
        AgentRole::Coordinator
            | AgentRole::Discovery
            | AgentRole::Specification
            | AgentRole::CaseAuthor
            | AgentRole::ProgramAuthor
            | AgentRole::Analyst
    )
}

fn coordinator<'a>(agents: &'a [Agent], previous: &str) -> Option<&'a Agent> {
    agents
        .iter()
        .filter(|a| a.role == AgentRole::Coordinator && !a.disabled)
        .min_by_key(|a| a.key != previous)
}

impl Session {
    pub(super) fn entry_origin(
        &mut self,
        ui: &mut Ui,
        origin: impl Into<Option<Origin>>,
        kind: Kind,
        key: &str,
        eligible: bool,
    ) {
        let origin = origin.into();
        provenance(ui, origin);
        if !eligible || origin != Some(Origin::Inferred) {
            return;
        }
        let owner = !matches!(kind, Kind::Action | Kind::Behavior | Kind::Case);
        if !action(ui, "Draft approval", self.denial(owner)) {
            return;
        }
        let Some(revision) = self.work.detail.as_ref().map(|d| d.target.revision) else {
            return;
        };
        if self.ask_coordinator(None) {
            let chat = &mut self.work.chat;
            let draft = chat.drafts.entry(chat.agent.clone()).or_default();
            if !draft.stage_approval(kind, key, revision) {
                self.notice =
                    Some("Finish or clear the existing draft before preparing an approval.".into());
            }
        }
    }

    pub(super) fn ask_coordinator(&mut self, reference: Option<String>) -> bool {
        let Some(detail) = &self.work.detail else {
            return false;
        };
        let Some(agent) = coordinator(&detail.definition.agents, &self.work.chat.agent) else {
            self.notice =
                Some("Add or enable a Coordinator for this Target to open its chat.".into());
            return false;
        };
        let key = agent.key.clone();
        self.conversation(Some(&key), reference);
        true
    }

    pub(super) fn refresh_messages(&mut self) {
        let Some(id) = self.selected else { return };
        let agent = self.work.chat.agent.clone();
        if agent.is_empty() {
            return;
        }
        self.net.read(
            Slot::Messages,
            move |api| async move { api.messages(id, Some(&agent)).await },
            |app, records| {
                app.work.chat.messages = records
                    .into_iter()
                    .filter(|m| Some(m.target_id) == app.selected && m.agent == app.work.chat.agent)
                    .collect();
            },
        );
    }

    pub(super) fn conversation(&mut self, key: Option<&str>, reference: Option<String>) {
        let Some(current) = self.work.detail.as_ref() else {
            return;
        };
        let selected = key
            .map(str::to_owned)
            .or_else(|| {
                let agents = &current.definition.agents;
                agents
                    .iter()
                    .find(|a| a.key == self.work.chat.agent && conversational(a.role))
                    .or_else(|| coordinator(agents, &self.work.chat.agent))
                    .or_else(|| {
                        agents
                            .iter()
                            .find(|a| conversational(a.role) && !a.disabled)
                    })
                    .or_else(|| agents.iter().find(|a| conversational(a.role)))
                    .map(|a| a.key.clone())
            })
            .unwrap_or_default();
        self.work.chat.open = true;
        if self.work.chat.agent != selected {
            self.work.chat.messages.clear();
            self.work.chat.agent.clone_from(&selected);
            self.net.cancel(Slot::Messages);
        }
        if let Some(context) = reference {
            let draft = self.work.chat.drafts.entry(selected).or_default();
            if draft.text.is_empty() && draft.context.is_empty() {
                draft.context = context;
                draft.pinned = None;
            } else {
                self.notice =
                    Some("Finish or clear the existing draft before attaching a reference.".into());
            }
        }
        self.refresh_messages();
        if self.work.providers.is_empty() {
            self.models();
        }
    }

    pub(super) fn toggle_chat(&mut self) {
        if self.work.chat.open {
            self.work.chat.open = false;
        } else {
            self.conversation(None, None);
        }
    }

    pub(super) fn chat_panel(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let was_open = self.work.chat.open;
        let mut open = was_open;
        let max_width = (ui.available_width() - 470.).clamp(300., 560.);
        Panel::right("target-chat")
            .default_size(354.)
            .size_range(300. ..=max_width)
            .frame(
                Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .inner_margin(12),
            )
            .show_collapsible(ui, &mut open, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                ScrollArea::vertical()
                    .id_salt("chat-panel")
                    .auto_shrink([false; 2])
                    .show(ui, |ui| self.chat(ui, current));
            });
        // The resize handle can open or close the panel independently of
        // the close button in its contents.
        if open != was_open && open != self.work.chat.open {
            self.toggle_chat();
        }
    }

    pub(super) fn chat(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let target = current.target.id;
        let agents = &current.definition.agents;
        let mut selected = self.work.chat.agent.clone();
        ui.horizontal(|ui| {
            let name = agents
                .iter()
                .find(|a| a.key == selected)
                .map(|a| if a.name.is_empty() { &a.key } else { &a.name });
            egui::ComboBox::from_id_salt("chat-agent")
                .width((ui.available_width() - 114.).max(100.))
                .truncate()
                .selected_text(
                    RichText::new(name.map(String::as_str).unwrap_or("Select Agent")).strong(),
                )
                .show_ui(ui, |ui| {
                    for agent in agents.iter().filter(|a| conversational(a.role)) {
                        ui.selectable_value(
                            &mut selected,
                            agent.key.clone(),
                            details([&*agent.name, &*agent.key]),
                        );
                    }
                })
                .response
                .on_hover_text("Choose an Agent");
            if ui
                .button("Reload")
                .on_hover_text("Refresh thread")
                .clicked()
            {
                self.refresh_messages();
            }
            if ui.button("×").on_hover_text("Close chat").clicked() {
                self.work.chat.open = false;
            }
        });
        if selected != self.work.chat.agent {
            self.conversation(Some(&selected), None);
        }
        let Some(agent) = agents.iter().find(|a| a.key == selected) else {
            ui.weak("Select an Agent with a chat role in this Target.");
            if ui.button("Manage Agents").clicked() {
                self.navigate(Page::Agents);
            }
            return;
        };
        let meta = details([
            &*agent.key,
            &agent.provider.to_string(),
            &*agent.model,
            &*agent.effort,
        ]);
        ui.add(egui::Label::new(RichText::new(&meta).weak()).truncate())
            .on_hover_text(meta);
        if let Some(provider) = self
            .work
            .providers
            .iter()
            .find(|p| p.provider == agent.provider)
            && !provider.available
        {
            ui.colored_label(ui.visuals().warn_fg_color, display_text(&provider.message));
        }
        let busy = self.work.chat.messages.iter().any(|m| m.status.active());
        let no_rights = self.denial(false);
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Turn in progress");
                if action(ui, "Interrupt", no_rights) {
                    let key = agent.key.clone();
                    self.net.submit(
                        move |api| async move { api.interrupt(target, &key).await },
                        |app, ()| app.refresh_messages(),
                    );
                }
            });
        }
        let here = self.work.chat_view(current);
        let draft = self.work.chat.drafts.entry(agent.key.clone()).or_default();
        let view = draft.show_view(ui, &here);
        if !draft.context.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Attached    {}", draft.context));
                if ui.button("Detach").clicked() {
                    draft.context.clear();
                }
            });
        }
        ui.separator();
        let remaining = ui.clip_rect().height() - (ui.cursor().top() - ui.min_rect().top());
        ScrollArea::vertical()
            .id_salt(("thread", target, &selected))
            .max_height((remaining - 157.).max(74.))
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if self.work.chat.messages.is_empty() {
                    ui.weak(if self.net.busy(Slot::Messages) {
                        "Loading thread…"
                    } else {
                        "Ask about the selection above or choose a prompt."
                    });
                }
                for message in &self.work.chat.messages {
                    ui.horizontal_wrapped(|ui| {
                        let speaker = match message.role {
                            MessageRole::User => "User",
                            MessageRole::Assistant => &agent.name,
                            MessageRole::System => "System",
                        };
                        ui.strong(speaker);
                        ui.weak(format!(
                            "{}  ·  {}",
                            message.created_at.format("%H:%M UTC"),
                            message.status
                        ))
                        .on_hover_text(format!(
                            "{}  ·  {}  {}",
                            message.created_at, message.model, message.effort
                        ));
                    });
                    if message.role == MessageRole::User
                        && let Some((body, reference)) = message
                            .content
                            .split_once("\n\nAirStrike context (reference only)\n")
                    {
                        ui.label(display_text(body));
                        ui.push_id(message.id, |ui| {
                            ui.collapsing("Reference", |ui| ui.weak(display_text(reference)))
                        });
                    } else {
                        ui.label(display_text(&message.content));
                    }
                    if !message.error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, display_text(&message.error));
                    }
                    ui.separator();
                }
            });
        let input = ui.add(
            TextEdit::multiline(&mut draft.text)
                .id_salt(("chat-draft", target, &selected))
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .hint_text("Ask about this view or type /edit for changes."),
        );
        let shortcut = input.has_focus()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        // Keep the original selection through navigation and refreshes while typing.
        if !draft.text.trim().is_empty() && draft.pinned.is_none() {
            draft.pinned = Some(view.clone());
        }
        let intent = draft.for_view(current, agent, &view, &here);
        let approval_denial = draft.approval_denial(current.target.access, current.target.revision);
        let denial = no_rights
            .or(agent.disabled.then_some("The Agent is disabled."))
            .or(busy.then_some("Wait for the active turn or interrupt it."))
            .or(intent.denial)
            .or(approval_denial);
        if draft.text.split_whitespace().next() == Some("/approve") {
            ui.weak(format!(
                "Revision {}   •   /approve TYPE KEY   •   operation, expected_behavior or case",
                current.target.revision
            ));
            ui.weak("Owners can also approve inferred drafts by type. Use host (unbound), resource (disabled), parameter, matrix, campaign (not retired) or program (inactive copy).");
        }
        if let Some(reason) = denial.filter(|_| !draft.text.trim().is_empty()) {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        } else if intent.action.is_some() {
            ui.strong(intent.hint);
        } else {
            ui.weak(intent.hint);
        }
        let mut send = false;
        ui.horizontal_wrapped(|ui| {
            send =
                call(ui, intent.label, denial) || (shortcut && denial.is_none() && intent.shortcut);
            draft.starters(ui, agent.role);
        });
        if send {
            let request = SendMessage {
                agent: selected.clone(),
                content: draft.body(current.target.revision),
                view: Some(view),
                action: intent.action,
            };
            let original = draft.clone();
            self.net.submit(
                move |api| async move { api.send_message(target, &request).await },
                move |app, receipt| {
                    if let Some(draft) = app.work.chat.drafts.get_mut(&selected)
                        && draft == &original
                    {
                        *draft = Composer::default();
                    }
                    if receipt.agent == app.work.chat.agent {
                        app.refresh_messages();
                    }
                    app.refresh();
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn toggling_chat_leaves_the_workspace_intact_and_drafts_stay_with_their_agent() {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let client = Client::new("http://127.0.0.1:0", "test-only").unwrap();
        let mut app = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
        let mut current = TargetDetail::default();
        current.target.id = Uuid::new_v4();
        current.definition.agents = serde_json::from_value(serde_json::json!([
            {"key":"lead","role":"coordinator"},
            {"key":"audit","role":"analyst"}
        ]))
        .unwrap();
        app.selected = Some(current.target.id);
        app.work.detail = Some(Arc::new(current));
        app.work.page = Page::Cases;
        app.toggle_chat();
        assert!(app.work.chat.open);
        assert_eq!(app.work.page, Page::Cases);
        app.work.chat.drafts.entry("lead".into()).or_default().text = "Question".into();
        app.conversation(Some("audit"), None);
        app.navigate(Page::Hosts);
        app.toggle_chat();
        assert!(!app.work.chat.open);
        let mut appearance = Appearance::read(None, &ctx);
        let modifiers = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::L,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ui| app.render(ui, &mut appearance, "Test"),
        )
        .textures_delta
        .clear();
        assert!(app.work.chat.open);
        assert_eq!(app.work.chat.agent, "audit");
        assert_eq!(app.work.page, Page::Hosts);
        assert!(app.work.chat.drafts["audit"].text.is_empty());
        crate::app::testing::click(&ctx, "×", |ui| app.render(ui, &mut appearance, "Test"));
        assert!(!app.work.chat.open);
        app.ask_coordinator(None);
        assert_eq!(app.work.chat.drafts["lead"].text, "Question");
        app.switch(Some(Uuid::new_v4()));
        assert!(!app.work.chat.open);
        assert!(app.work.chat.drafts.is_empty());
        assert!(app.work.chat.agent.is_empty());
    }

    #[test]
    fn asking_the_coordinator_never_reuses_an_unrelated_thread() {
        let mut agents = [
            Agent {
                key: "audit".into(),
                role: AgentRole::Analyst,
                ..Default::default()
            },
            Agent {
                key: "first".into(),
                role: AgentRole::Coordinator,
                ..Default::default()
            },
            Agent {
                key: "other".into(),
                role: AgentRole::Coordinator,
                ..Default::default()
            },
        ];
        assert_eq!(coordinator(&agents, "other").unwrap().key, "other");
        assert_eq!(coordinator(&agents, "audit").unwrap().key, "first");
        agents[1].disabled = true;
        agents[2].disabled = true;
        assert!(coordinator(&agents, "other").is_none());
    }

    #[test]
    fn iteration_needs_explicit_coordinator_submission_and_ignores_attached_commands() {
        let mut draft = Composer {
            context: "/iterate".into(),
            text: "Give me a summary".into(),
            ..Default::default()
        };
        assert!(draft.intent(AgentRole::Coordinator).shortcut);
        for request in [
            "/iterate",
            "/iterate smoke",
            "/run smoke",
            "/edit tests",
            "/approve action save",
        ] {
            draft.text = request.into();
            let intent = draft.intent(AgentRole::Coordinator);
            assert!(!intent.shortcut);
            assert!(intent.denial.is_none());
            assert!(draft.intent(AgentRole::Analyst).denial.is_some());
        }
        draft.text = "/run ".into();
        assert!(draft.intent(AgentRole::Coordinator).denial.is_some());
    }
    #[test]
    fn a_detail_shortcut_preserves_unsent_drafts_and_pins_the_reviewed_revision() {
        let mut draft = Composer::default();
        assert!(draft.stage_approval(Kind::Host, "mac", 17));
        assert_eq!(draft.body(18), "/approve host mac @17");
        assert!(!draft.intent(AgentRole::Coordinator).shortcut);
        assert!(draft.approval_denial(Access::Owner, 18).is_some());
        assert!(!draft.stage_approval(Kind::Program, "report", 18));
        assert_eq!(draft.text, "/approve host mac @17");
        draft.text.clear();
        draft.context = "Run reference".into();
        assert!(!draft.stage_approval(Kind::Case, "login", 18));
        assert!(draft.text.is_empty());
        assert_eq!(draft.context, "Run reference");
    }

    #[test]
    fn editor_labels_and_approval_aliases_preserve_the_original_command_tokens() {
        for (kind, label, token) in [
            (Kind::Dimension, "parameter", "dimension"),
            (Kind::Action, "operation", "action"),
            (Kind::Behavior, "expected behavior", "behavior"),
            (Kind::Case, "test case", "case"),
        ] {
            let mut draft = Composer::default();
            assert_eq!(kind.label(), label);
            assert!(draft.stage_approval(kind, "item", 8));
            assert_eq!(draft.body(9), format!("/approve {token} item @8"));
            assert_eq!(draft.approval_denial(Access::Owner, 8), None);
        }
        for alias in ["operation", "expected_behavior", "expected-behavior"] {
            let draft = Composer {
                text: format!("/approve {alias} item @8"),
                ..Default::default()
            };
            assert_eq!(draft.approval_denial(Access::Operator, 8), None);
            assert!(draft.approval_denial(Access::Operator, 9).is_some());
        }
    }

    #[test]
    fn new_approvals_require_the_owner_and_the_reviewed_revision() {
        let mut draft = Composer::default();
        for kind in [
            "host",
            "resource",
            "dimension",
            "parameter",
            "matrix",
            "campaign",
            "program",
        ] {
            draft.text = format!("/approve {kind} smoke");
            assert_eq!(draft.approval_denial(Access::Owner, 6), None);
            assert!(draft.approval_denial(Access::Operator, 6).is_some());
            assert_eq!(draft.body(6), format!("/approve {kind} smoke @6"));
            draft.text.push_str(" @6");
            assert_eq!(draft.approval_denial(Access::Owner, 6), None);
            assert!(draft.approval_denial(Access::Owner, 7).is_some());
        }
        for invalid in [
            "",
            "run smoke",
            "host",
            "host local 6",
            "host local @6 extra",
        ] {
            draft.text = format!("/approve {invalid}");
            assert!(draft.approval_denial(Access::Owner, 6).is_some());
        }
        draft.text = "/approve case smoke".into();
        assert_eq!(draft.approval_denial(Access::Operator, 6), None);
    }

    #[test]
    fn context_is_separate_and_approval_pins_the_visible_revision() {
        let draft = Composer {
            text: "/approve action save".into(),
            context: "/run elsewhere".into(),
            ..Default::default()
        };
        assert_eq!(
            draft.body(23),
            "/approve action save @23\n\nAirStrike context (reference only)\n/run elsewhere"
        );
        assert!(!conversational(AgentRole::Judge));
        assert!(conversational(AgentRole::Analyst));
        let mut command = Composer {
            text: "/approve\tbehavior\nshown".into(),
            ..Default::default()
        };
        assert_eq!(command.body(17), "/approve\tbehavior\nshown @17");
        command.text = "/approve behavior shown @5".into();
        assert_eq!(command.body(17), "/approve behavior shown @5");
    }
}
