use super::{widgets::*, *};
use crate::inputs::{choice, field, multiline};

#[derive(Default)]
pub(super) struct Settings {
    metadata: Option<UpdateTarget>,
    archive_revision: Option<i32>,
    revisions: Vec<Revision>,
    seen: Option<(i32, Arc<Definition>)>,
    members: Vec<Member>,
    principal: String,
    access: Access,
    remove: bool,
    pending: Option<(Uuid, ChangeMembership)>,
}

fn metadata(target: &Target) -> UpdateTarget {
    UpdateTarget {
        revision: target.revision,
        name: target.name.clone(),
        description: target.description.clone(),
        source: target.source.clone(),
        source_revision: target.source_revision.clone(),
        archived: target.archived,
    }
}

impl Session {
    pub(super) fn load_settings(&mut self) {
        let Some(current) = &self.work.detail else {
            return;
        };
        let target = current.target.id;
        self.net.read(
            Slot::Revisions,
            move |api| async move { api.revisions(target).await },
            |app, items| app.work.settings.revisions = items,
        );
        if current.target.access == Access::Owner {
            self.net.read(
                Slot::Members,
                move |api| async move { api.members(target).await },
                |app, items| app.work.settings.members = items,
            );
        } else {
            self.work.settings.members.clear();
        }
    }

    fn update(&mut self, id: Uuid, body: UpdateTarget) {
        self.net.submit(
            move |api| async move { api.update_target(id, &body).await },
            |app, updated| {
                app.work.settings.metadata = None;
                app.work.settings.archive_revision = None;
                app.notice = Some(format!(
                    "Saved {} at revision {}.",
                    updated.name, updated.revision
                ));
                if let Some(detail) = &mut app.work.detail {
                    Arc::make_mut(detail).target = updated;
                }
                app.refresh();
            },
        );
    }

    pub(super) fn settings(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let target = &current.target;
        let id = target.id;
        let owner = target.access == Access::Owner;
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Settings.title());
            if ui.button("Refresh settings").clicked() {
                self.load_settings();
            }
            if action(ui, "Edit definition JSON", self.denial(false)) {
                self.edit(Editor::create(current, Kind::Definition));
            }
        });
        ui.monospace(id.to_string());
        section(ui, "Source");
        let denial = self.denial(true);
        let mut changes = None;
        if let Some(form) = &mut self.work.settings.metadata {
            field(ui, "Name", &mut form.name);
            field(ui, "Source", &mut form.source);
            field(ui, "Source revision", &mut form.source_revision);
            multiline(ui, "Description", &mut form.description, 2);
            let stale = form.revision != target.revision;
            if stale {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "The source revision changed. Reopen the editor before saving.",
                );
            }
            if call(
                ui,
                "Save source",
                denial.or(stale.then_some("The Target changed.")),
            ) {
                changes = Some(form.clone());
            }
            if ui.button("Cancel").clicked() {
                self.work.settings.metadata = None;
            }
        } else {
            ui.label(details([target.name.as_str(), &target.source_revision]));
            if !target.source.is_empty() {
                ui.monospace(&target.source);
            }
            ui.weak("Source metadata identifies the build. Local file access requires separate server authorization.");
            if action(ui, "Edit source", denial) {
                self.work.settings.metadata = Some(metadata(target));
            }
        }
        if let Some(body) = changes {
            self.update(id, body);
        }
        if owner {
            section(ui, "Membership");
            for member in &self.work.settings.members {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&member.name);
                    ui.label(member.access.to_string());
                    ui.monospace(member.id.to_string());
                    if action(ui, "Change", denial) {
                        self.work.settings.principal = member.id.to_string();
                        self.work.settings.access = member.access;
                        self.work.settings.remove = false;
                        self.work.settings.pending = None;
                    }
                });
            }
            let state = &mut self.work.settings;
            field(ui, "Principal UUID", &mut state.principal);
            ui.horizontal_wrapped(|ui| {
                choice(ui, "Access", &mut state.access, Access::ALL);
                ui.checkbox(&mut state.remove, "Remove access");
            });
            let principal = state.principal.trim().parse::<Uuid>().ok();
            let body = ChangeMembership {
                access: (!state.remove).then_some(state.access),
            };
            if state
                .pending
                .as_ref()
                .is_some_and(|(prior, b)| Some(*prior) != principal || *b != body)
            {
                state.pending = None;
            }
            let reviewed = state.pending.is_some();
            let caption = match (state.remove, reviewed) {
                (true, true) => "Confirm removal",
                (_, true) => "Confirm access change",
                _ => "Review membership change",
            };
            if reviewed && self.me.as_ref().map(|m| m.id) == principal {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "This changes your own access to the Target.",
                );
            }
            if call(
                ui,
                caption,
                denial.or(principal
                    .is_none()
                    .then_some("Enter a valid principal UUID.")),
            ) && let Some(person) = principal
            {
                if reviewed {
                    self.net.submit(
                        move |api| async move { api.change_membership(id, person, &body).await },
                        |app, members| {
                            app.net.cancel(Slot::Members);
                            if app
                                .work
                                .detail
                                .as_ref()
                                .is_some_and(|d| d.target.access == Access::Owner)
                            {
                                app.work.settings.members = members;
                            }
                            app.work.settings.principal.clear();
                            app.work.settings.pending = None;
                            app.work.settings.remove = false;
                            app.refresh();
                        },
                    );
                } else {
                    state.pending = Some((person, body));
                }
            }
        }
        section(ui, "Definition history");
        for revision in &self.work.settings.revisions {
            let version = revision.revision;
            ui.horizontal_wrapped(|ui| {
                if ui.link(format!("Revision {version}")).clicked() {
                    self.net.read(
                        Slot::Revision,
                        move |api| async move { api.revision(id, version).await },
                        move |app, definition| {
                            app.work.settings.seen = Some((version, Arc::new(definition)))
                        },
                    );
                }
                ui.label(&revision.reason);
                ui.weak(format!(
                    "{}   •   {}",
                    revision.actor,
                    revision.created_at.format("%Y-%m-%d %H:%M UTC")
                ));
            });
        }
        if let Some((rev, definition)) = self.work.settings.seen.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Revision {rev}"));
                if action(ui, "Restore into a new revision", self.denial(false)) {
                    self.edit(Editor::restore(current, (*definition).clone(), rev));
                }
                if ui.button("Close history").clicked() {
                    self.work.settings.seen = None;
                }
            });
            ui.columns(2, |cols| {
                cols[0].strong("Historical");
                json(&mut cols[0], definition.as_ref());
                cols[1].strong("Current");
                json(&mut cols[1], &current.definition);
            });
        }
        if owner {
            section(
                ui,
                if target.archived {
                    "Restore Target"
                } else {
                    "Archive Target"
                },
            );
            ui.weak("Archived Targets retain their run evidence and become read-only.");
            let reviewed = self.work.settings.archive_revision == Some(target.revision);
            let label = match (target.archived, reviewed) {
                (true, false) => "Restore Target",
                (true, true) => "Confirm restore",
                (false, false) => "Archive Target",
                (false, true) => "Confirm archive",
            };
            let unavailable = (self.stale || self.net.write_key().is_some())
                .then_some("Wait for a current server response.");
            ui.horizontal(|ui| {
                if action(ui, label, unavailable) {
                    if reviewed {
                        let mut body = metadata(target);
                        body.archived = !target.archived;
                        self.update(id, body);
                    } else {
                        self.work.settings.archive_revision = Some(target.revision);
                    }
                }
                if reviewed && ui.button("Cancel").clicked() {
                    self.work.settings.archive_revision = None;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn downgrade_discards_owner_data_and_unfinished_membership_changes() {
        let ctx = Context::default();
        let client = Client::new(airstrike_sdk::DEFAULT_URL, "test-only-token").unwrap();
        let mut session = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
        let mut detail = TargetDetail::default();
        detail.target.access = Access::Owner;
        session.set_detail(detail.clone());
        session.work.settings.members.push(Member::default());
        session.work.settings.principal = Uuid::new_v4().to_string();
        session.net.read(
            Slot::Members,
            |_| std::future::pending::<Result<Vec<Member>, Error>>(),
            |app, members| app.work.settings.members = members,
        );
        detail.target.access = Access::Operator;
        session.set_detail(detail);
        assert!(!session.net.busy(Slot::Members));
        assert!(session.work.settings.members.is_empty());
        assert!(session.work.settings.principal.is_empty());
        assert!(session.denial(true).is_some());
    }
}
