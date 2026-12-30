//! AirStrike workspaces. Rows carry commands over stable keys from one
//! snapshot. Untrusted content is normalized by the sheet before drawing.

use crate::{
    draft::Section,
    navigation::Workspace,
    scope,
    sheet::{self, Tone},
    state::{Command as Cmd, Matrix, Page, Session, Store},
};
use airstrike_model::*;
use airstrike_sdk::light;
use serde::Serialize;
use uuid::Uuid;

pub type Sheet = sheet::Sheet<Cmd>;
type Row = sheet::Row<Cmd>;
type Button = sheet::Button<Cmd>;

pub struct Context<'a> {
    pub session: &'a Session,
    pub store: &'a Store,
    pub detail: &'a TargetDetail,
}

pub fn json(value: &impl Serialize) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "Unable to display record".into())
}

pub fn quantity(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

pub fn source_revision(value: &str) -> &str {
    if value.is_empty() {
        "Unpinned source"
    } else {
        value
    }
}

fn optional<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() { fallback } else { value }
}

pub fn name(key: &str, title: &str) -> String {
    if title.is_empty() || key == title {
        key.into()
    } else {
        format!("{title} · {key}")
    }
}

fn short(id: Uuid) -> String {
    let text = id.to_string();
    text[text.len() - 8..].to_owned()
}

fn counts(value: &Counts) -> String {
    let fields = [
        (value.fail, "failed"),
        (value.running, "running"),
        (value.blocked, "blocked"),
        (value.error, "error"),
        (value.inconclusive, "inconclusive"),
        (value.not_run, "not run"),
        (value.pass, "passed"),
    ];
    let labels = fields
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect::<Vec<_>>();
    if labels.is_empty() {
        "No selected assertions".into()
    } else {
        labels.join(" · ")
    }
}

pub fn labels(values: &Labels) -> String {
    if values.is_empty() {
        return "Default".into();
    }
    values
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn join(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        empty.into()
    } else {
        items.join(", ")
    }
}

fn run_row(run: &RunSummary) -> Row {
    let status = light(
        &run.counts,
        matches!(
            run.status,
            State::Running | State::Stopping | State::Aborting
        ),
    );
    let scope = match (run.scope.campaign.as_str(), run.scope.host.as_str()) {
        ("", "") => {
            if run.scope.cases.is_empty() {
                "Target".into()
            } else {
                run.scope.cases.join(", ")
            }
        }
        ("", host) => format!("Host {host}"),
        (campaign, "") => campaign.to_owned(),
        (campaign, host) => format!("{campaign} · {host}"),
    };
    let scope = if let Some(slice) = &run.scope.slice {
        format!("Slice {} · {scope}", slice.number)
    } else {
        scope
    };
    let note = format!(
        "{} · {}/{}",
        run.status,
        run.finished_jobs,
        quantity(run.job_count as usize, "job")
    );
    let text = format!(
        "{}{}\n\n{} UTC\n{}\nSource  {}\nHosts  {}\nTest cases  {}\nActor  {}\n\nScope\n{}",
        scope::requested(&run.scope).map_or_else(String::new, |s| format!("{s}\n")),
        counts(&run.counts),
        run.created_at.format("%F %T"),
        run.id,
        source_revision(&run.source_revision),
        join(&run.hosts, "Awaiting placement"),
        join(&run.cases, "None"),
        run.actor,
        json(&run.scope)
    );
    Row::new(run.id, format!("{}  {scope}", short(run.id)), note)
        .badge(
            status.into(),
            format!("{} {}", status.symbol(), status.label()),
        )
        .detail(text)
        .open("Jobs", Cmd::Go(Page::Run(run.id)))
        .action(
            'M',
            "Live matrix",
            Cmd::Go(Page::Matrix(Matrix::Frozen(run.id))),
        )
        .action('p', "Frozen plan", Cmd::Go(Page::Plan(Some(run.id))))
        .action(
            'v',
            "Report",
            Cmd::Go(Page::Report(run.id, airstrike_sdk::ReportFormat::Text)),
        )
}

pub fn targets(session: &Session) -> Sheet {
    let mut page = Sheet::new(
        "Targets",
        "Choose a project to open its workspace.",
        if session.me.as_ref().is_some_and(|me| me.admin) {
            "No accessible Targets. Press a to register one."
        } else if session.me.is_some() {
            "No accessible Targets. Ask an owner for access."
        } else {
            "Waiting for an authenticated session…"
        },
    );
    if let Some(me) = &session.me {
        page.actions.push(
            Button::new('a', "New Target", Cmd::NewTarget)
                .require(me.admin, "Administrator access required"),
        );
    }
    for target in &session.targets {
        let activity = session
            .activity
            .as_ref()
            .filter(|a| a.target == target.id)
            .map(|a| {
                if let Some((state, totals)) = &a.latest {
                    format!(
                        "{} unfinished · latest run {state}\n{}\n\n",
                        a.open_runs,
                        counts(totals)
                    )
                } else {
                    "No recorded runs yet.\n\n".into()
                }
            })
            .unwrap_or_default();
        let status = if target.archived {
            "Archived".to_owned()
        } else {
            target.access.to_string()
        };
        page.push(
            Row::new(
                target.id,
                &target.name,
                format!(
                    "r{} · {}",
                    target.revision,
                    source_revision(&target.source_revision)
                ),
            )
            .badge(
                if target.archived {
                    Tone::Muted
                } else {
                    Tone::Accent
                },
                status,
            )
            .detail(format!(
                "{activity}{}\n\nSource  {}\nRevision  {}\nAccess  {}\nUpdated  {} UTC\n\n{}",
                target.description,
                optional(&target.source, "Unspecified"),
                source_revision(&target.source_revision),
                target.access,
                target.updated_at.format("%F %T"),
                target.id
            ))
            .open("Open", Cmd::Target(target.id)),
        );
    }
    page
}

impl Context<'_> {
    fn operator(&self, button: Button) -> Button {
        button
            .require(
                self.detail.target.access != Access::Viewer,
                "Operator access required",
            )
            .require(!self.detail.target.archived, "Unarchive the Target first")
    }

    pub(crate) fn coordinator(&self) -> Option<&Agent> {
        self.detail
            .definition
            .agents
            .iter()
            .find(|agent| agent.role == AgentRole::Coordinator && !agent.disabled)
    }

    fn coordinator_draft(&self, key: char, label: &str, prompt: String) -> Button {
        let coordinator = self.coordinator();
        let agent = coordinator.map_or_else(String::new, |a| a.key.clone());
        self.operator(Button::new(key, label, Cmd::Compose(agent, prompt)))
            .require(coordinator.is_some(), "Enable a Coordinator first")
    }

    fn owner(&self, button: Button) -> Button {
        button.require(
            self.detail.target.access == Access::Owner,
            "Owner access required",
        )
    }

    fn launch_actions(&self, sheet: &mut Sheet, scope: LaunchScope) {
        sheet.action('s', "Preview run", Cmd::preview(scope.clone()));
        sheet.action('S', "Narrow scope", Cmd::scope(scope));
    }

    fn run_count(&self, count: usize) -> String {
        let mut text = quantity(count, "run");
        if self.store.history.before.is_some() {
            text.push_str(" loaded");
        }
        text
    }

    fn history_action(&self, sheet: &mut Sheet) {
        if self.store.history.before.is_some() {
            sheet.action('n', "Load older runs", Cmd::MoreRuns);
            sheet.subtitle.push_str(" · n older runs");
        }
    }

    pub fn overview(&self) -> Sheet {
        let target = &self.detail.target;
        let def = &self.detail.definition;
        let mut page = Sheet::new(
            "Overview",
            format!(
                "{} · {} · {} · {}",
                quantity(def.hosts.len(), "Host"),
                quantity(def.cases.len(), "test case"),
                quantity(def.behaviors.len(), "expected behavior"),
                self.run_count(self.store.history.rows.len())
            ),
            "",
        );
        self.launch_actions(&mut page, LaunchScope::default());
        let metadata = if target.archived {
            "Restore Target"
        } else {
            "Edit Target"
        };
        page.actions
            .push(self.owner(Button::new('e', metadata, Cmd::EditTarget)));
        page.actions.push(self.operator(Button::new(
            'u',
            "Definition JSON",
            Cmd::Definition(None),
        )));
        page.action('z', "Revisions", Cmd::Go(Page::Revisions));
        page.actions
            .push(self.owner(Button::new('w', "Members", Cmd::Go(Page::Members))));
        page.action('g', "Activity", Cmd::Go(Page::Events));
        if let Some(latest) = self.store.history.rows.first() {
            let mut row = run_row(latest);
            row.title = format!("Latest · {}", row.title);
            if let Some(previous) = self
                .store
                .history
                .rows
                .iter()
                .skip(1)
                .find(|prior| prior.scope == latest.scope && prior.digest == latest.digest)
            {
                let delta = |now: u32, earlier: u32| i64::from(now) - i64::from(earlier);
                row.detail = format!(
                    "Since {} with the same plan\n{:+} failed · {:+} blocked · {:+} passed\n\n{}",
                    short(previous.id),
                    delta(latest.counts.fail, previous.counts.fail),
                    delta(latest.counts.blocked, previous.counts.blocked),
                    delta(latest.counts.pass, previous.counts.pass),
                    row.detail
                );
            }
            page.push(row);
        }
        let unresolved = self
            .store
            .incidents
            .iter()
            .filter(|i| {
                !matches!(
                    i.status,
                    IncidentStatus::Resolved | IncidentStatus::Dismissed
                )
            })
            .collect::<Vec<_>>();
        if !unresolved.is_empty() {
            page.push(
                Row::new(
                    "incidents",
                    "Open incidents",
                    format!("{} need a decision", unresolved.len()),
                )
                .badge(Tone::Warn, "! Review")
                .detail(
                    unresolved
                        .iter()
                        .map(|i| format!("{} · {}", i.status, i.title))
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
                .open("Incidents", Cmd::Go(Page::Incidents)),
            );
        }
        let unavailable = def
            .hosts
            .iter()
            .filter(|h| h.disabled || h.binding.is_empty())
            .count();
        if unavailable != 0 {
            page.push(
                Row::new(
                    "capacity",
                    "Unavailable Hosts",
                    format!("{unavailable} disabled or unbound"),
                )
                .badge(Tone::Warn, "! Attention")
                .open("Resources", Cmd::Go(Page::Collection(Section::Hosts))),
            );
        }
        let subtitle = if target.archived {
            "Archived"
        } else {
            "Working definition"
        };
        page.push(Row::new("target", &target.name, subtitle)
            .badge(Tone::Accent, format!("r{}",target.revision))
            .detail(format!("{}\n\nSource  {}\nBuild  {}\nTarget ID  {}\n\nChanges apply to future previews. Open a run for its frozen plan.",
                target.description, optional(&target.source,"Unspecified"), source_revision(&target.source_revision), target.id))
            .open("Revisions", Cmd::Go(Page::Revisions)));
        for ws in Workspace::ALL.into_iter().skip(1) {
            let item = match ws {
                Workspace::Hosts => format!(
                    "{} bound · {}",
                    def.hosts.len() - unavailable,
                    quantity(def.resources.len(), "resource")
                ),
                Workspace::Matrix if !def.matrices.is_empty() => format!(
                    "{} · {}",
                    quantity(def.matrices.len(), "table"),
                    quantity(
                        def.matrices.iter().map(|m| m.variants.len()).sum(),
                        "configuration"
                    )
                ),
                Workspace::Matrix => format!(
                    "{} · {}",
                    quantity(def.actions.len(), "operation"),
                    quantity(def.behaviors.len(), "expected behavior")
                ),
                Workspace::Cases => format!(
                    "{} enabled",
                    def.cases.iter().filter(|c| !c.disabled).count()
                ),
                Workspace::Campaigns => format!(
                    "{} active",
                    def.campaigns.iter().filter(|c| !c.retired).count()
                ),
                Workspace::Runs => format!("{} unfinished", self.store.history.active().count()),
                Workspace::Agents => format!(
                    "{} enabled",
                    def.agents.iter().filter(|a| !a.disabled).count()
                ),
                Workspace::Programs => format!(
                    "{} active in this Target",
                    def.programs.iter().filter(|p| p.active).count()
                ),
                Workspace::Incidents => format!("{} open", unresolved.len()),
                _ => unreachable!(),
            };
            page.push(
                Row::new(ws.digit(), format!("{}  {}", ws.digit(), ws.label()), item)
                    .open("Open", Cmd::Go(Page::root(ws))),
            );
        }
        page
    }

    pub fn revisions(&self) -> Sheet {
        let mut sheet = Sheet::new(
            "Settings · Definition history",
            "Open a revision to inspect and compare its contents.",
            "No revision history available.",
        );
        for rev in &self.store.revisions {
            sheet.push(
                Row::new(
                    rev.revision,
                    format!("r{} · {}", rev.revision, rev.reason),
                    &rev.actor,
                )
                .detail(format!(
                    "{} UTC\n\nDigest  {}",
                    rev.created_at.format("%F %T"),
                    rev.digest
                ))
                .open("Compare", Cmd::Go(Page::Revision(rev.revision))),
            );
        }
        sheet
    }

    pub fn revision(&self, rev: i32) -> Sheet {
        let mut sheet = Sheet::new(
            format!(
                "Settings · r{rev} → working r{}",
                self.detail.target.revision
            ),
            "Select a collection to compare definitions. Press i for full-screen reading.",
            "Loading this revision…",
        );
        let Some((_, historical)) = self.store.historical.as_ref().filter(|(n, _)| *n == rev)
        else {
            return sheet;
        };
        let before = serde_json::json!(historical);
        let after = serde_json::json!(self.detail.definition);
        if let Some(fields) = before.as_object() {
            for (key, value) in fields {
                let changed = *value != after[key];
                let (tone, label) = if changed {
                    (Tone::Warn, "Changed")
                } else {
                    (Tone::Muted, "Unchanged")
                };
                let text = if changed {
                    format!("r{rev}\n{}\n\nWorking\n{}", json(value), json(&after[key]))
                } else {
                    json(value)
                };
                sheet.push(
                    Row::new(key, key, "")
                        .badge(tone, label)
                        .detail(text)
                        .open("Read", Cmd::Inspect),
                );
            }
            sheet
                .rows
                .sort_by_key(|row| matches!(row.tone, Tone::Muted));
        }
        sheet.actions.push(self.operator(Button::new(
            'u',
            "Restore in editor",
            Cmd::Definition(Some(rev)),
        )));
        sheet
    }

    pub fn members(&self) -> Sheet {
        let mut sheet = Sheet::new(
            "Settings · Target members",
            "Access applies only to this Target.",
            "No membership records available.",
        );
        let manage = |button| self.operator(self.owner(button));
        sheet
            .actions
            .push(manage(Button::new('a', "Grant access", Cmd::Member(None))));
        for member in &self.store.members {
            sheet.push(
                Row::new(member.id, &member.name, member.id.to_string())
                    .badge(Tone::Accent, member.access.to_string())
                    .detail(json(member))
                    .button(manage(Button::new(
                        'e',
                        "Change access",
                        Cmd::Member(Some(member.id)),
                    )))
                    .button(manage(Button::new('D', "Revoke", Cmd::Revoke(member.id)))),
            );
        }
        sheet
    }

    pub fn events(&self) -> Sheet {
        let mut sheet = Sheet::new(
            "Activity",
            format!(
                "Recent events · newest first · through sequence {}",
                self.store.event_cursor
            ),
            if self.store.event_cursor > 0 {
                "Loading recent activity…"
            } else {
                "No events yet."
            },
        );
        for e in self.store.events.iter().rev() {
            let mut row = Row::new(
                e.sequence,
                &e.kind,
                e.created_at.format("%F %T UTC").to_string(),
            )
            .detail(format!("Sequence  {}\n\n{}", e.sequence, json(&e.data)));
            if let Some(run) = e.run_id {
                row = row.open("Run", Cmd::Go(Page::Run(run)));
            }
            sheet.push(row);
        }
        sheet
    }

    pub fn runs(&self) -> Sheet {
        let mut sheet = Sheet::new(
            Workspace::Runs.label(),
            format!(
                "{} · {} unfinished · newest first",
                self.run_count(self.store.history.rows.len()),
                self.store.history.active().count()
            ),
            "No runs yet. Press s to preview a Target run.",
        );
        self.launch_actions(&mut sheet, LaunchScope::default());
        self.history_action(&mut sheet);
        sheet.action('G', "Open by ID", Cmd::FindRun);
        for run in &self.store.history.rows {
            sheet.push(run_row(run));
        }
        sheet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_picker_distinguishes_unpinned_sources_and_single_items() {
        let mut session = Session::default();
        session.targets.push(Target::default());
        assert!(targets(&session).rows[0].note.contains("Unpinned source"));
        assert_eq!(quantity(1, "job"), "1 job");
        assert_eq!(quantity(0, "test case"), "0 test cases");
        assert_eq!(quantity(2, "Host"), "2 Hosts");
    }

    #[test]
    fn viewers_can_preview_but_cannot_edit_or_create_targets() {
        let session = Session {
            me: Some(Me::default()),
            ..Session::default()
        };
        assert!(targets(&session).actions[0].disabled.is_some());
        let detail = TargetDetail::default();
        let store = Store::default();
        let context = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        let overview = context.overview();
        let button = |key| {
            overview
                .actions
                .iter()
                .find(|button| button.key == key)
                .unwrap()
        };
        assert!(button('s').disabled.is_none());
        assert!(button('u').disabled.is_some());
        assert!(button('e').disabled.is_some());
    }

    #[test]
    fn archived_targets_allow_owner_restore_and_block_membership_changes() {
        let session = Session::default();
        let mut detail = TargetDetail::default();
        detail.target.access = Access::Owner;
        detail.target.archived = true;
        let mut store = Store::default();
        store.members.push(Member::default());
        let context = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        assert!(
            context
                .overview()
                .actions
                .iter()
                .any(|button| button.label == "Restore Target" && button.disabled.is_none())
        );
        let members = context.members();
        assert!(
            members
                .actions
                .iter()
                .chain(&members.rows[0].actions)
                .all(|button| button.disabled.is_some())
        );
    }

    #[test]
    fn compare_only_runs_from_matching_plans() {
        let session = Session::default();
        let detail = TargetDetail::default();
        let mut store = Store::default();
        let run = |digest: &str, fail| RunSummary {
            digest: digest.to_owned(),
            counts: Counts {
                fail,
                ..Counts::default()
            },
            ..RunSummary::default()
        };
        store.history.rows = vec![run("new", 4), run("old", 12), run("new", 2)];
        let context = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        assert!(context.overview().rows[0].detail.contains("+2 failed"));
    }
}
mod calibration;
mod inventory;
mod matrix;
mod programs;
mod run;
