//! Native application shell and lifecycle of an authenticated client.
use crate::{
    appearance::{Appearance, primary, rgb},
    editor::{Editor, EditorAction, FormData, Kind, SaveState},
    navigation::{self, Page},
    network::{Network, Slot},
};
use airstrike_model::*;
use airstrike_sdk::{Client, Error, EventQuery, Theme, display_text};
use eframe::egui::{
    self, Align, Button, CentralPanel, Context, Frame, Layout, Margin, Panel, RichText, ScrollArea,
    TextEdit, Ui,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

mod cases;
mod chat;
mod evidence;
mod history;
mod incidents;
mod inventory;
mod matrix;
mod plan;
mod programs;
mod results;
mod runs;
mod settings;
mod targets;
#[cfg(test)]
pub(crate) mod testing;
mod widgets;

pub struct Desktop {
    appearance: Appearance,
    url: String,
    token: String,
    error: Option<String>,
    session: Option<Session>,
}

struct Session {
    net: Network<Session>,
    me: Option<Me>,
    catalog: Catalog,
    targets: Vec<Target>,
    search: String,
    archived: bool,
    create: Option<CreateTarget>,
    selected: Option<Uuid>,
    work: Workspace,
    theme: Theme,
    stale: bool,
    error: Option<String>,
    notice: Option<String>,
    signed_out: bool,
    refresh_at: Instant,
}

#[derive(Default)]
struct Workspace {
    detail: Option<Arc<TargetDetail>>,
    history: history::History,
    launch: plan::Launch,
    execution: runs::Execution,
    inventory: inventory::Inventory,
    incidents: incidents::Incidents,
    matrix: matrix::Matrix,
    review: results::Review,
    settings: settings::Settings,
    chat: chat::Chat,
    catalog: programs::CatalogView,
    feed: evidence::Feed,
    export: Option<evidence::Export>,
    library: cases::Library,
    bindings: Vec<Binding>,
    providers: Vec<ProviderCatalog>,
    editor: Option<Editor>,
    cursor: Option<i64>,
    page: Page,
}

impl Desktop {
    pub fn new(ctx: &Context, url: String) -> Self {
        let mut app = Self {
            appearance: Appearance::load(ctx),
            url,
            token: String::new(),
            error: None,
            session: None,
        };
        app.connect(ctx, Client::from_env_at(app.url.trim()));
        app
    }

    fn connect(&mut self, ctx: &Context, client: Result<Client, Error>) {
        match client {
            Ok(client) => {
                self.error = None;
                self.url = client.base_url().to_owned();
                self.session = Some(Session::start(ctx, client, self.appearance.theme));
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn login(&mut self, ui: &mut Ui) {
        let pending = self.session.is_some();
        let mut submit = false;
        let surface = ui.visuals().faint_bg_color;
        let edge = ui.visuals().window_stroke;
        CentralPanel::default()
            .frame(Frame::new().fill(surface))
            .show(ui, |ui| {
                let h = ui.available_height();
                ui.add_space(((h - 435.) * 0.4).max(22.));
                ui.vertical_centered(|ui| {
                    Frame::new()
                        .fill(ui.visuals().panel_fill)
                        .stroke(edge)
                        .corner_radius(12)
                        .inner_margin(30)
                        .show(ui, |ui| {
                            ui.set_width(415.);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                navigation::brand(ui);
                                ui.add_space(14.);
                                if pending {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label("Connecting…");
                                        if ui.button("Cancel").clicked() {
                                            self.session = None;
                                        }
                                    });
                                    return;
                                }
                                ui.heading("Connect to a server");
                                ui.weak("Leave the token blank for shared access.");
                                ui.add_space(8.);
                                let name = ui.strong("Server URL");
                                ui.add(
                                    TextEdit::singleline(&mut self.url)
                                        .desired_width(f32::INFINITY)
                                        .hint_text(airstrike_sdk::DEFAULT_URL),
                                )
                                .labelled_by(name.id);
                                let label = ui.strong("Access token");
                                let response = ui
                                    .add(
                                        TextEdit::singleline(&mut self.token)
                                            .password(true)
                                            .desired_width(f32::INFINITY),
                                    )
                                    .labelled_by(label.id);
                                if response.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    submit = true;
                                }
                                if let Some(error) = &self.error {
                                    ui.colored_label(ui.visuals().error_fg_color, error);
                                }
                                ui.add_space(10.);
                                let button = Button::new((
                                    egui::Atom::grow(),
                                    RichText::new("Connect")
                                        .color(ui.visuals().selection.stroke.color),
                                    egui::Atom::grow(),
                                ))
                                .fill(ui.visuals().hyperlink_color)
                                .min_size(egui::vec2(ui.available_width(), 35.));
                                submit |= ui
                                    .add_enabled(!self.url.trim().is_empty(), button)
                                    .clicked();
                            });
                        });
                    ui.add_space(12.);
                    self.appearance.picker(ui);
                });
            });
        if submit && !pending {
            let token = std::mem::take(&mut self.token);
            let client = if token.is_empty() {
                Client::open(self.url.trim())
            } else {
                Client::new(self.url.trim(), token.trim())
            };
            self.connect(ui.ctx(), client);
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if let Some(session) = &mut self.session {
            session.tick(ui.ctx());
            if session.signed_out {
                self.error = session.error.take();
                self.session = None;
                ui.ctx().memory_mut(|memory| memory.data.clear());
            }
        }
        if let Some(session) = &mut self.session
            && session.me.is_some()
        {
            session.render(ui, &mut self.appearance, &self.url);
        } else {
            self.login(ui);
        }
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl Session {
    fn start(ctx: &Context, client: Client, theme: Theme) -> Self {
        let mut net = Network::<Self>::new(ctx, client);
        net.read(
            Slot::Login,
            |api| async move { tokio::try_join!(api.me(), api.targets(), api.catalog()) },
            |session, (me, targets, catalog)| {
                session.me = Some(me);
                session.targets = targets;
                session.catalog = catalog;
            },
        );
        Self::new(net, theme)
    }

    fn new(net: Network<Self>, theme: Theme) -> Self {
        Self {
            net,
            me: None,
            catalog: Catalog::default(),
            targets: vec![],
            selected: None,
            search: String::new(),
            archived: false,
            create: None,
            work: Workspace::default(),
            theme,
            stale: false,
            error: None,
            notice: None,
            signed_out: false,
            refresh_at: Instant::now() + Duration::from_secs(15),
        }
    }

    fn tick(&mut self, ctx: &Context) {
        while let Some(reply) = self.net.poll() {
            match reply.result {
                Ok(apply) => {
                    if reply.slot == Slot::Write {
                        self.error = None;
                    }
                    apply(self);
                }
                Err(error) => self.failed(reply.slot, error),
            }
            if self.signed_out {
                return;
            }
        }
        if self.me.is_none() {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        if Instant::now() >= self.refresh_at
            && !self.net.busy(Slot::Snapshot)
            && !self.net.busy(Slot::Targets)
        {
            self.refresh();
        }
        if let Some(id) = self.selected
            && !self.stale
        {
            self.refresh_completed(id);
        }
        if let Some(id) = self.selected
            && self.work.detail.is_some()
            && !self.stale
            && !self.net.busy(Slot::Events)
            && let Some(after) = self.work.cursor
        {
            let query = EventQuery {
                after,
                limit: 250,
                wait_ms: 7000,
            };
            self.net.read(
                Slot::Events,
                move |api| async move { api.events(id, &query).await },
                Session::observe_events,
            );
        }
    }

    fn observe_events(&mut self, page: EventPage) {
        let Some(cursor) = self.work.cursor else {
            return;
        };
        if page.more {
            // Events invalidate the displayed snapshot. A new baseline and
            // snapshot cover an entire backlog in a bounded number of reads.
            self.work.cursor = None;
            self.refresh_at = Instant::now();
        } else if page.next > cursor {
            self.work.cursor = Some(page.next);
            self.refresh_at = self
                .refresh_at
                .min(Instant::now() + Duration::from_millis(500));
        }
    }

    fn failed(&mut self, slot: Slot, error: Error) {
        if slot == Slot::Login || error.is_unauthorized() {
            self.signed_out = true;
            if slot == Slot::Login && error.is_unauthorized() && !self.net.has_credentials() {
                self.error = Some("This server requires an access token.".into());
                return;
            }
        } else if matches!(slot, Slot::Snapshot | Slot::Events)
            && (error.is_forbidden() || error.status() == Some(404))
        {
            self.switch(None);
        } else if slot == Slot::Members && error.is_forbidden() {
            self.work.settings = settings::Settings::default();
            self.stale = true;
            self.refresh_at = Instant::now() + Duration::from_secs(4);
        } else if matches!(slot, Slot::Snapshot | Slot::Targets | Slot::Events)
            || error.status().is_none()
        {
            self.stale = true;
            self.refresh_at = Instant::now() + Duration::from_secs(4);
        } else if error.is_conflict() {
            self.refresh();
        }
        self.error = Some(display_text(&error.to_string()));
    }

    fn switch(&mut self, id: Option<Uuid>) {
        self.net.reset();
        self.selected = id;
        self.work = Workspace::default();
        self.create = None;
        self.notice = None;
        self.error = None;
        self.stale = false;
        self.refresh();
    }

    fn set_detail(&mut self, detail: TargetDetail) {
        let revision_changed = self
            .work
            .detail
            .as_ref()
            .is_none_or(|prior| prior.target.revision != detail.target.revision);
        if detail.target.access != Access::Owner
            && self
                .work
                .detail
                .as_ref()
                .is_some_and(|prior| prior.target.access == Access::Owner)
        {
            self.net.cancel(Slot::Members);
            self.work.settings = settings::Settings::default();
        }
        self.work.detail = Some(Arc::new(detail));
        if revision_changed {
            self.load_bindings();
            if self.work.page == Page::Matrix && self.work.matrix.is_working() {
                self.working_matrix();
            }
        }
    }

    fn refresh(&mut self) {
        self.refresh_at = Instant::now() + Duration::from_secs(15);
        if let Some(id) = self.selected {
            let baseline = self.work.cursor.is_none() || self.stale;
            if baseline {
                self.net.cancel(Slot::Events);
                self.work.cursor = None;
            }
            self.net.read(
                Slot::Snapshot,
                move |api| history::snapshot(api, id, baseline),
                move |app, snapshot| {
                    let history::Snapshot {
                        cursor,
                        detail,
                        page,
                        open,
                    } = snapshot;
                    if Some(detail.target.id) != app.selected {
                        return;
                    }
                    if let Some(cursor) = cursor {
                        app.work.cursor = Some(cursor);
                    }
                    app.stale = false;
                    app.set_detail(detail);
                    app.work.history.recent(id, page, open);
                    if app.work.page == Page::Settings {
                        app.load_settings();
                    }
                    if !app.net.busy(Slot::Incidents) {
                        app.load_incidents();
                    }
                    if app.work.chat.open && !app.net.busy(Slot::Messages) {
                        app.refresh_messages();
                    }
                    app.refresh_selected_run();
                },
            );
        } else {
            self.net.read(
                Slot::Targets,
                |api| async move { api.targets().await },
                |app, targets| {
                    app.targets = targets;
                    app.stale = false;
                },
            );
        }
    }

    fn load_bindings(&mut self) {
        if let Some(id) = self.selected {
            self.net.read(
                Slot::Bindings,
                move |api| async move { api.bindings(id).await },
                |app, records| app.work.bindings = records,
            );
        }
    }

    fn denial(&self, owner: bool) -> Option<&'static str> {
        if self.stale {
            return Some("Reconnect and refresh before making changes.");
        }
        if self.net.write_key().is_some() {
            return Some("Wait for the pending command or reconcile its request ID.");
        }
        let Some(detail) = &self.work.detail else {
            return Some("Select a Target.");
        };
        if detail.target.archived {
            return Some("This Target is archived.");
        }
        if owner && detail.target.access != Access::Owner {
            return Some("Owner access required.");
        }
        if detail.target.access == Access::Viewer {
            return Some("Operator or owner access required.");
        }
        None
    }

    fn edit(&mut self, editor: Editor) {
        self.error = None;
        self.notice = None;
        self.work.editor = Some(editor);
    }

    fn modal(&mut self, ctx: &Context) {
        let Some(detail) = self.work.detail.clone() else {
            return;
        };
        let Some(kind) = self.work.editor.as_ref().map(|e| e.kind) else {
            return;
        };
        let data = FormData {
            bindings: &self.work.bindings,
            providers: &self.work.providers,
            current: &detail,
            denial: self.denial(matches!(kind, Kind::Host | Kind::Resource)),
            state: match self.net.write_key() {
                None => SaveState::Ready,
                Some(_) if self.net.busy(Slot::Write) => SaveState::Sending,
                Some(id) => SaveState::Uncertain(id),
            },
            error: self.error.as_deref(),
        };
        match self
            .work
            .editor
            .as_mut()
            .and_then(|editor| editor.show(ctx, &data))
        {
            Some(EditorAction::Cancel) => self.work.editor = None,
            Some(EditorAction::Reconcile) => self.net.retry(),
            Some(EditorAction::Save(body)) => {
                self.error = None;
                let id = detail.target.id;
                self.net.submit(
                    move |client| async move { client.save_definition(id, &body).await },
                    |app, updated| {
                        if let Some(editor) = app.work.editor.take()
                            && editor.kind == Kind::Matrix
                        {
                            app.work.matrix.select_table(
                                editor
                                    .saved_matrix_key(&updated.definition)
                                    .unwrap_or_default(),
                            );
                        }
                        app.notice = Some(format!("Saved revision {}.", updated.target.revision));
                        app.set_detail(updated);
                        app.refresh();
                    },
                );
            }
            None => {}
        }
    }

    fn navigate(&mut self, page: Page) {
        self.work.page = page;
        self.work.execution.confirm = None;
        match page {
            Page::Settings => self.load_settings(),
            Page::Agents => self.models(),
            Page::Results => self.ensure_run(),
            Page::Incidents => self.load_incidents(),
            _ => {}
        }
    }

    fn route(&mut self, page: Page) {
        match page {
            Page::Matrix if !self.work.matrix.frozen => self.working_matrix(),
            Page::Matrix => self.frozen_matrix(),
            Page::Plan if self.work.launch.plan.is_none() => {
                self.plan(self.work.launch.scope.clone())
            }
            _ => self.navigate(page),
        }
    }

    fn render(&mut self, ui: &mut Ui, appearance: &mut Appearance, url: &str) {
        self.work.chat.guard_pick(ui);
        self.theme = appearance.theme;
        let p = self.theme.palette();
        let detail = self.work.detail.clone();
        if detail.is_some()
            && self.work.editor.is_none()
            && self.work.export.is_none()
            && ui.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::L,
                )
            })
        {
            self.toggle_chat();
        }
        let frame = Frame::new()
            .fill(rgb(p.surface))
            .inner_margin(Margin::symmetric(18, 10));
        Panel::top("session")
            .frame(frame)
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    navigation::brand(ui);
                    ui.separator();
                    if self.selected.is_some() {
                        if ui
                            .add_enabled(self.net.write_key().is_none(), Button::new("All Targets"))
                            .clicked()
                        {
                            self.switch(None);
                        }
                        if let Some(current) = detail.as_deref() {
                            let t = &current.target;
                            ui.allocate_ui_with_layout(
                                egui::vec2((ui.available_width() - 409.).max(60.), 28.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&t.name).strong())
                                            .truncate(),
                                    )
                                    .on_hover_text(&t.name);
                                },
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.work.detail.is_some()
                            && ui
                                .selectable_label(self.work.chat.open, "Chat")
                                .on_hover_text("Toggle chat panel (Ctrl / Command + Shift + L)")
                                .clicked()
                        {
                            self.toggle_chat();
                        }
                        let disconnect = if self.net.has_credentials() {
                            "Sign out"
                        } else {
                            "Switch server"
                        };
                        if ui.button(disconnect).clicked() {
                            self.error = None;
                            self.signed_out = true;
                        }
                        appearance.picker(ui);
                        if ui.button("Refresh").clicked() {
                            self.error = None;
                            self.refresh();
                        }
                    });
                });
            });
        Panel::bottom("server")
            .resizable(false)
            .frame(frame.inner_margin(Margin::symmetric(18, 5)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (color, message) = if self.stale {
                        (p.yellow, "Stale data")
                    } else {
                        (p.green, "Connected")
                    };
                    ui.colored_label(rgb(color), message);
                    if !self.net.has_credentials() {
                        ui.weak("Shared access");
                    }
                    ui.weak(url);
                    if let Some(me) = &self.me {
                        ui.weak(format!("•   {}", me.name));
                    }
                    if let Some(current) = &detail {
                        ui.separator();
                        ui.label(widgets::details([
                            current.target.access.to_string().as_str(),
                            &format!("r{}", current.target.revision),
                            &current.target.source_revision,
                        ]));
                    }
                    if self.net.busy(Slot::Write) || self.net.busy(Slot::Snapshot) {
                        ui.spinner();
                    }
                });
            });
        if self.notice.is_some() || self.error.is_some() || self.net.write_key().is_some() {
            Panel::top("feedback")
                .frame(frame)
                .resizable(false)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(key) = self.net.write_key() {
                            if self.net.busy(Slot::Write) {
                                ui.label("Awaiting server acknowledgment…");
                            } else {
                                ui.label(format!("Delivery uncertain   {key}"));
                                if ui.button("Reconcile request").clicked() {
                                    self.net.retry();
                                }
                            }
                        }
                        if let Some(error) = &self.error {
                            ui.colored_label(rgb(p.red), error);
                        } else if let Some(info) = &self.notice {
                            ui.label(info);
                        }
                        if ui.button("Dismiss").clicked() {
                            self.error = None;
                            self.notice = None;
                        }
                    });
                });
        }
        if let Some(current) = self.work.detail.clone() {
            let compact = self.work.chat.open && ui.available_width() < 1110.;
            Panel::left("target-pages")
                .resizable(false)
                .exact_size(if compact { 54. } else { 212. })
                .frame(frame.inner_margin(Margin::symmetric(if compact { 7 } else { 11 }, 5)))
                .show(ui, |ui| {
                    ScrollArea::vertical().id_salt("rail").show(ui, |ui| {
                        if let Some(page) = navigation::rail(ui, self.work.page) {
                            self.route(page);
                        }
                    });
                });
            self.chat_panel(ui, &current);
        }
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(rgb(p.bg))
                    .inner_margin(Margin::symmetric(26, 22)),
            )
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt((self.selected, self.work.page))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        match self.selected {
                            Some(_) => {
                                if let Some(current) = self.work.detail.clone() {
                                    match self.work.page {
                                        Page::Cases => self.cases(ui, &current),
                                        Page::Campaigns => self.campaigns(ui, &current),
                                        Page::Results => self.results(ui),
                                        Page::Agents => self.agents(ui, &current),
                                        Page::Programs => self.programs(ui, &current),
                                        Page::Incidents => self.incidents(ui, &current),
                                        Page::Settings => self.settings(ui, &current),
                                        Page::Matrix => self.matrix(ui, &current),
                                        Page::Hosts => self.hosts(ui, &current),
                                        Page::Plan => self.launch_page(ui, &current),
                                        Page::Runs => self.runs(ui, &current),
                                        Page::Overview => self.overview(ui, &current),
                                    }
                                } else if self.net.busy(Slot::Snapshot) {
                                    ui.spinner();
                                    ui.weak("Opening Target…");
                                } else {
                                    ui.label("Refresh to retry, or return to All Targets.");
                                }
                            }
                            None => self.picker(ui),
                        }
                    });
            });
        self.modal(ui.ctx());
        self.export_modal(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(ctx: &Context, access: Access) -> Session {
        let client = Client::new(airstrike_sdk::DEFAULT_URL, "test-only-token").unwrap();
        let mut owner = Session::new(Network::new(ctx, client), Theme::MaterialLight);
        owner.me = Some(Me::default());
        let mut detail = TargetDetail::default();
        detail.target.access = access;
        detail.target.name = "Example".into();
        owner.selected = Some(detail.target.id);
        owner.work.detail = Some(Arc::new(detail));
        owner
    }

    #[test]
    fn shared_access_skips_the_token_prompt_and_offers_server_switching() {
        let ctx = Context::default();
        let url = airstrike_sdk::DEFAULT_URL;
        let client = Client::open(url).unwrap();
        let mut app = Desktop {
            appearance: Appearance::read(None, &ctx),
            url: url.into(),
            token: String::new(),
            error: None,
            session: Some(Session::new(
                Network::new(&ctx, client),
                Theme::MaterialLight,
            )),
        };
        let labels = |app: &mut Desktop| {
            let mut frame = ctx.run_ui(Default::default(), |ui| app.draw(ui));
            frame.textures_delta.clear();
            frame
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let pending = labels(&mut app);
        assert!(pending.iter().any(|label| label == "Connecting…"));
        assert!(!pending.iter().any(|label| label == "Access token"));
        app.session.as_mut().unwrap().me = Some(Me::default());
        let connected = labels(&mut app);
        assert!(connected.iter().any(|label| label == "Switch server"));
        assert!(connected.iter().any(|label| label == "Shared access"));
        assert!(!connected.iter().any(|label| label == "Sign out"));
    }

    #[test]
    fn all_target_pages_render_with_local_data_across_themes_and_window_sizes() {
        let ctx = Context::default();
        let mut appearance = Appearance::read(None, &ctx);
        let mut owner = session(&ctx, Access::Owner);
        let detail = Arc::make_mut(owner.work.detail.as_mut().unwrap());
        detail.definition =
            serde_json::from_str(include_str!("../../../../examples/document-checks.json"))
                .unwrap();
        detail.target.name = "Long multiword Target name ".repeat(5);
        let run = Run::default();
        owner.work.execution.selected = Some(run.id);
        owner.work.execution.run = Some(Arc::new(run));
        owner.work.launch.plan = Some(Arc::new(Plan::default()));
        for theme in Theme::ALL {
            appearance.theme = theme;
            appearance.apply(&ctx);
            for size in [egui::vec2(850., 580.), egui::vec2(1220., 826.)] {
                for &(_, pages) in navigation::GROUPS.iter().chain([&("", &[Page::Plan][..])]) {
                    for &page in pages {
                        owner.work.page = page;
                        let input = egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            ..Default::default()
                        };
                        let mut frame = ctx.run_ui(input, |ui| {
                            owner.render(ui, &mut appearance, airstrike_sdk::DEFAULT_URL);
                        });
                        assert!(
                            frame.shapes.iter().any(|s| {
                                matches!(&s.shape, egui::Shape::Text(t)
                                if t.pos.x > 212. && t.galley.text().ends_with(page.title()))
                            }),
                            "{page:?} in {theme:?} at {size:?}"
                        );
                        assert_eq!(owner.work.page, page);
                        assert_eq!(owner.theme, theme);
                        frame.textures_delta.clear();
                    }
                }
            }
        }
    }

    #[test]
    fn event_cursor_accepts_new_changes_and_rebases_a_backlog_without_draining_it() {
        let mut owner = session(&Context::default(), Access::Owner);
        let notify = |next, more| EventPage {
            next,
            more,
            ..Default::default()
        };
        assert_eq!(owner.work.cursor, None);
        owner.work.cursor = Some(650_000);
        owner.observe_events(notify(650_010, false));
        owner.observe_events(notify(650_005, false));
        assert_eq!(owner.work.cursor, Some(650_010));
        owner.observe_events(notify(650_260, true));
        assert!(owner.refresh_at <= Instant::now());
        assert_eq!(owner.work.cursor, None);
        owner.observe_events(notify(650_270, false));
        assert_eq!(owner.work.cursor, None);
    }

    #[test]
    fn permissions_and_stale_state_disable_mutations() {
        let ctx = Context::default();
        let viewer = session(&ctx, Access::Viewer);
        assert!(viewer.denial(false).is_some());
        let mut operator = session(&ctx, Access::Operator);
        assert!(operator.denial(false).is_none());
        assert!(operator.denial(true).is_some());
        operator.stale = true;
        assert!(operator.denial(false).is_some());
        let mut owner = session(&ctx, Access::Owner);
        assert!(owner.denial(true).is_none());
        Arc::make_mut(owner.work.detail.as_mut().unwrap())
            .target
            .archived = true;
        assert!(owner.denial(true).is_some());
    }

    #[tokio::test]
    async fn leaving_the_target_clears_cached_records_history_and_drafts() {
        let ctx = Context::default();
        let mut owner = session(&ctx, Access::Owner);
        owner.work.cursor = Some(42);
        Arc::make_mut(&mut owner.work.history.rows).push(RunSummary::default());
        owner.edit(Editor::create(
            owner.work.detail.as_ref().unwrap(),
            Kind::Action,
        ));
        let field = egui::Id::unique("draft");
        ctx.data_mut(|data| data.insert_temp(field, "first".to_owned()));
        owner.switch(None);
        assert!(owner.work.history.rows.is_empty());
        assert!(owner.work.detail.is_none());
        assert!(owner.work.editor.is_none());
        assert_eq!(owner.work.cursor, None);
        assert!(ctx.data(|data| data.get_temp::<String>(field)).is_none());
    }
}
