//! Send the application's stable selection instead of sampling rendered labels,
//! editor fields, Agent instructions, host notes or potentially sensitive logs.
use super::*;

impl Workspace {
    pub(in crate::app) fn chat_view(&self, current: &TargetDetail) -> ChatView {
        let mut view = ChatView {
            target_id: current.target.id,
            revision: current.target.revision,
            page: match self.page {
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
            .into(),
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
        if self.selected != Some(view.target_id) || !self.ask_coordinator(None) {
            return;
        }
        let chat = &mut self.work.chat;
        let draft = chat.drafts.entry(chat.agent.clone()).or_default();
        if !draft.text.is_empty() || !draft.context.is_empty() {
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
    pub(super) fn show_view(&mut self, ui: &mut Ui, here: &ChatView) -> ChatView {
        let view = self.pinned.as_ref().unwrap_or(here);
        let mut label = format!("{} · r{}", view.page, view.revision);
        if !view.kind.is_empty() {
            label.push_str(&format!(" · {} {}", view.kind, view.key));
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
                view.column,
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
        }
        self.pinned.as_ref().unwrap_or(here).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
