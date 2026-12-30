use super::{widgets::*, *};

#[derive(Default)]
pub(super) struct Incidents {
    pub items: Arc<Vec<Incident>>,
    pub selected: Option<Uuid>,
    note: String,
    command: IncidentCommand,
    reviewed: Option<(Uuid, IncidentAction)>,
    closed: bool,
}

impl Incidents {
    pub(super) fn visible_incident(&self) -> Option<&Incident> {
        self.items
            .iter()
            .find(|item| Some(item.id) == self.selected && (self.closed || !closed(item)))
    }
}

fn allowed(command: IncidentCommand, state: IncidentStatus) -> bool {
    use IncidentCommand::*;
    match command {
        Note | Review => true,
        Investigate | Propose => {
            matches!(state, IncidentStatus::Open | IncidentStatus::Investigating)
        }
        Approve | Deny => state == IncidentStatus::AwaitingApproval,
        Resolve | Dismiss => matches!(
            state,
            IncidentStatus::Open | IncidentStatus::Investigating | IncidentStatus::Approved
        ),
    }
}

fn owner_only(command: IncidentCommand) -> bool {
    matches!(
        command,
        IncidentCommand::Approve
            | IncidentCommand::Deny
            | IncidentCommand::Resolve
            | IncidentCommand::Dismiss
    )
}

pub(super) fn closed(incident: &Incident) -> bool {
    matches!(
        incident.status,
        IncidentStatus::Resolved | IncidentStatus::Dismissed
    )
}

impl Session {
    pub(super) fn load_incidents(&mut self) {
        let Some(id) = self.selected else { return };
        self.net.read(
            Slot::Incidents,
            move |api| async move { api.incidents(id).await },
            |app, items| app.work.incidents.items = Arc::new(items),
        );
    }

    pub(super) fn incident(&mut self, id: Uuid) {
        self.navigate(Page::Incidents);
        let state = &mut self.work.incidents;
        if state.selected != Some(id) {
            state.selected = Some(id);
            state.note.clear();
            state.reviewed = None;
            state.command = IncidentCommand::Note;
        }
        if state.items.iter().any(|item| item.id == id && closed(item)) {
            state.closed = true;
        }
    }

    pub(super) fn incidents(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let items = self.work.incidents.items.clone();
        let open = items.iter().filter(|i| !closed(i)).count();
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Incidents.title());
            ui.weak(format!("{open} open"));
            ui.checkbox(&mut self.work.incidents.closed, "Include closed");
            if ui.button("Refresh incidents").clicked() {
                self.load_incidents();
            }
        });
        let mut choose = None;
        for entry in items
            .iter()
            .filter(|i| self.work.incidents.closed || !closed(i))
        {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.work.incidents.selected == Some(entry.id), &entry.title)
                    .clicked()
                {
                    choose = Some(entry.id);
                }
                ui.weak(entry.status.to_string().replace('_', " "));
                ui.weak(entry.updated_at.format("%d %b %H:%M UTC").to_string());
            });
        }
        if let Some(id) = choose {
            self.incident(id);
        }
        let Some(entry) = items.iter().find(|item| {
            Some(item.id) == self.work.incidents.selected
                && (self.work.incidents.closed || !closed(item))
        }) else {
            ui.weak(if open == 0 {
                "No open incidents."
            } else {
                "Select an incident to inspect the timeline and available actions."
            });
            return;
        };
        section(ui, &entry.title);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("{}   •   r{}", short(entry.id), entry.revision));
            if ui
                .link(format!("Open run {}", short(entry.run_id)))
                .clicked()
            {
                self.open_run(entry.run_id, entry.job_id);
            }
            if ui.link("Ask Coordinator").clicked() {
                self.ask_about(self.work.chat_view(current));
            }
        });
        ui.label(display_text(&entry.detail));
        if !entry.proposal.is_empty() {
            ui.strong("Proposed operation");
            ui.monospace(display_text(&entry.proposal));
        }
        if !entry.resolution.is_empty() {
            ui.label(display_text(&entry.resolution));
        }
        ui.collapsing(
            format!("Timeline   •   {}", quantity(entry.actions.len(), "action")),
            |ui| {
                for record in &entry.actions {
                    ui.strong(format!(
                        "{}   •   {}   •   {}",
                        record.command,
                        record.actor,
                        record.created_at.format("%Y-%m-%d %H:%M UTC")
                    ));
                    ui.label(display_text(&record.note));
                    if let Some(id) = record.request_id {
                        ui.monospace(format!(
                            "Request {id}    •    Target revision {}",
                            record.target_revision
                        ));
                    }
                    if !record.digest.is_empty() {
                        ui.monospace(&record.digest);
                    }
                    ui.separator();
                }
            },
        );
        let state = &mut self.work.incidents;
        let options: Vec<_> = IncidentCommand::ALL
            .iter()
            .copied()
            .filter(|cmd| allowed(*cmd, entry.status))
            .collect();
        if !allowed(state.command, entry.status) {
            state.command = IncidentCommand::Note;
            state.reviewed = None;
        }
        crate::inputs::choice(ui, "Action", &mut state.command, &options);
        let command = state.command;
        use IncidentCommand::*;
        ui.weak(match command {
            Note => "Add an observation to the timeline.",
            Investigate => "Request read-only Solver diagnostics. This action can call a model.",
            Propose => "Describe the exact action, effect, risk, rollback and verification.",
            Approve => "Authorize only the displayed proposal. Approval does not execute it.",
            Deny => "Decline this proposal and return the incident to open.",
            Resolve => "Describe independent verification. Resolution may release this job’s quarantined resources.",
            Dismiss => "Explain the dismissal. Quarantined work must be verified before release.",
            Review => "Ask the Incident Reviewer for a deterministic improvement. This action can call a model.",
        });
        crate::inputs::multiline(ui, "Note", &mut state.note, 3);
        let body = IncidentAction {
            revision: entry.revision,
            command,
            note: state.note.clone(),
        };
        let needed =
            matches!(command, Note | Propose | Resolve | Dismiss) && body.note.trim().is_empty();
        if state
            .reviewed
            .as_ref()
            .is_some_and(|(id, action)| *id != entry.id || *action != body)
        {
            state.reviewed = None;
        }
        let reviewed = state.reviewed.is_some();
        let reason = self
            .denial(owner_only(command))
            .or(needed.then_some("Provide a note for this action."));
        ui.horizontal_wrapped(|ui| {
            let caption = if command == Note {
                "Add note".into()
            } else if reviewed {
                format!("Confirm {command} at r{}", entry.revision)
            } else {
                format!("Review {command}")
            };
            if call(ui, &caption, reason) {
                let target = current.target.id;
                let id = entry.id;
                if reviewed || command == Note {
                    let original = body.note.clone();
                    self.net.submit(
                        move |api| async move { api.incident_action(target, id, &body).await },
                        move |app, _| {
                            let state = &mut app.work.incidents;
                            if state.selected == Some(id) && state.note == original {
                                state.note.clear();
                                state.command = Note;
                                state.reviewed = None;
                            }
                            app.load_incidents();
                            app.refresh();
                        },
                    );
                } else {
                    self.work.incidents.reviewed = Some((id, body));
                }
            }
            if reviewed && ui.button("Cancel").clicked() {
                self.work.incidents.reviewed = None;
            }
            if let Some(reason) = reason {
                ui.weak(reason);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owner_decisions_require_the_expected_state() {
        for command in [IncidentCommand::Approve, IncidentCommand::Deny] {
            assert!(owner_only(command));
            for &status in IncidentStatus::ALL {
                assert_eq!(
                    allowed(command, status),
                    status == IncidentStatus::AwaitingApproval
                );
            }
        }
        assert!(owner_only(IncidentCommand::Resolve));
        assert!(!allowed(
            IncidentCommand::Resolve,
            IncidentStatus::AwaitingApproval
        ));
        assert!(!allowed(IncidentCommand::Dismiss, IncidentStatus::Resolved));
        assert!(allowed(IncidentCommand::Review, IncidentStatus::Resolved));
    }
}
