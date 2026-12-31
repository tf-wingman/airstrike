//! Stage gates and turn allocations. No execution or review action exists here.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, types::Json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub(super) enum Kind {
    Understand,
    Inspect,
    Scope,
    Describe,
    Implement,
    Maintain,
}

use Kind::*;

impl Kind {
    pub const ALL: [Self; 6] = [Understand, Inspect, Scope, Describe, Implement, Maintain];

    pub fn name(self) -> &'static str {
        match self {
            Understand => "understand",
            Inspect => "inspect",
            Scope => "scope",
            Describe => "describe",
            Implement => "implement",
            Maintain => "maintain",
        }
    }

    fn needs(self, earlier: Self) -> bool {
        self as usize > earlier as usize && !(self == Inspect && earlier == Understand)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub(super) enum Status {
    Pending,
    Running,
    Waiting,
    Stopped,
    Failed,
    Completed,
    Skipped,
}

use Status::*;

/// Each attempt has a fresh ID. A late result cannot update a replacement assignment.
#[derive(Clone, Debug, Serialize, Deserialize, FromRow)]
pub(super) struct Assignment {
    pub id: Uuid,
    pub stage: Kind,
    pub attempt: i32,
    pub run_id: Option<Uuid>,
    pub status: Status,
    pub instruction: String,
    pub base: String,
    pub revision: String,
    pub allowance: i32,
    pub spent: i32,
    pub completed: i64,
    pub total: i64,
    pub message: String,
    pub gaps: Json<Vec<String>>,
    pub active_turns: Vec<String>,
    #[serde(skip_serializing)]
    pub pending_write: Option<Value>,
}

impl Assignment {
    pub fn new(stage: Kind) -> Self {
        Self {
            id: Uuid::now_v7(),
            stage,
            attempt: 1,
            run_id: None,
            status: Pending,
            instruction: String::new(),
            base: String::new(),
            revision: String::new(),
            allowance: 0,
            spent: 0,
            completed: 0,
            total: 0,
            message: if stage == Maintain {
                "Wait for a run report.".into()
            } else {
                String::new()
            },
            gaps: Json(Vec::new()),
            active_turns: Vec::new(),
            pending_write: None,
        }
    }

    pub fn replace(&mut self) {
        *self = Self {
            attempt: self.attempt + 1,
            ..Self::new(self.stage)
        }
    }

    pub fn finish(&mut self, status: Status, message: impl Into<String>) {
        self.status = status;
        self.message = message.into();
        self.active_turns.clear();
        self.pending_write = None;
    }
}

pub(super) fn overall(stages: &[Assignment]) -> Status {
    [Running, Failed, Stopped, Waiting]
        .into_iter()
        .find(|&state| stages.iter().any(|item| item.status == state))
        .unwrap_or(Completed)
}

/// Reopen only dependent work. The two independent inventories do not invalidate each other.
pub(super) fn reopen(
    stages: &mut [Assignment],
    kind: Kind,
    instruction: &str,
) -> Result<(), &'static str> {
    if stages
        .iter()
        .any(|s| s.stage.needs(kind) && s.status == Running)
    {
        return Err("Stop the dependent stage before changing its inputs.");
    }
    for item in stages {
        if item.stage == kind {
            let run_id = item.run_id;
            let previous = item.instruction.clone();
            item.replace();
            item.instruction = if instruction.is_empty() {
                previous
            } else {
                instruction.to_owned()
            };
            item.run_id = run_id;
        } else if item.stage.needs(kind) && (item.status != Pending || item.run_id.is_some()) {
            item.replace();
        }
    }
    Ok(())
}

pub(super) struct Gates<'a> {
    pub automatic: &'a BTreeMap<String, bool>,
    pub approved: Option<Kind>,
    pub head: &'a str,
    pub max_turns: i32,
    pub used: i32,
    pub parallel: usize,
    pub inspect_tests: bool,
}

pub(super) fn free_turns(stages: &[Assignment], limit: i32, used: i32) -> i32 {
    let reserved: i32 = stages
        .iter()
        .filter(|s| s.status == Running)
        .map(|s| s.allowance - s.spent)
        .sum();
    (limit - used - reserved).max(0)
}

impl Gates<'_> {
    /// Reserve turns before launching workers. Unspent turns return to the next stage.
    fn allowance(&self, stage: Kind, free: i32) -> i32 {
        match stage {
            Understand => ((self.max_turns + 4) / 5).min(free),
            Inspect if !self.inspect_tests => 0,
            Inspect => ((self.max_turns + 11) / 12).min(free),
            Scope => (free + 3) / 4,
            Describe => (2 * free + 4) / 5,
            Implement if free > 1 => free - 1,
            Implement | Maintain => free,
        }
    }

    /// Return only newly claimed assignments. Human gates apply to a stage once, including
    /// after server restarts. A manual stage start does not authorize the next stage.
    pub fn dispatch(&self, stages: &mut [Assignment]) -> Vec<Uuid> {
        let mut free = free_turns(stages, self.max_turns, self.used);
        let running = stages.iter().filter(|s| s.status == Running).count();
        let mut available = self.parallel.saturating_sub(running);
        let mut claimed = Vec::new();
        for index in 0..stages.len() {
            let kind = stages[index].stage;
            let approved = self.approved == Some(kind);
            if !(stages[index].status == Pending || (approved && stages[index].status == Waiting))
                || (kind == Maintain && stages[index].run_id.is_none())
                || stages
                    .iter()
                    .any(|s| kind.needs(s.stage) && !matches!(s.status, Completed | Skipped))
            {
                continue;
            }
            let item = &mut stages[index];
            if !approved && !self.automatic.get(kind.name()).copied().unwrap_or(false) {
                item.status = Waiting;
                item.message = "Review the inputs, then approve this stage to start it.".into();
                continue;
            }
            if available == 0 {
                continue;
            }
            item.base = self.head.to_owned();
            item.allowance = self.allowance(kind, free);
            item.status = Running;
            item.message = "Preparing the authorized snapshot.".into();
            claimed.push(item.id);
            free -= item.allowance;
            available -= 1;
        }
        claimed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage_set() -> Vec<Assignment> {
        Kind::ALL.into_iter().map(Assignment::new).collect()
    }

    fn auto() -> BTreeMap<String, bool> {
        Kind::ALL
            .into_iter()
            .map(|s| (s.name().to_owned(), true))
            .collect()
    }

    fn gates(automatic: &BTreeMap<String, bool>) -> Gates<'_> {
        Gates {
            automatic,
            approved: None,
            head: "abc",
            max_turns: 100,
            used: 0,
            parallel: 2,
            inspect_tests: true,
        }
    }

    #[test]
    fn independent_inspection_can_finish_before_approved_assessment() {
        let mut stages = stage_set();
        let mut policy = auto();
        policy.insert("understand".into(), false);
        policy.insert("scope".into(), false);
        let mut rules = gates(&policy);
        assert_eq!(rules.dispatch(&mut stages), [stages[1].id]);
        assert_eq!(stages[0].status, Waiting);
        stages[1].finish(Completed, "Existing tests inventoried");
        assert!(rules.dispatch(&mut stages).is_empty());
        rules.approved = Some(Understand);
        assert_eq!(rules.dispatch(&mut stages), [stages[0].id]);
        stages[0].finish(Completed, "Product examined");
        assert!(rules.dispatch(&mut stages).is_empty());
        assert_eq!(stages[2].status, Waiting);
        assert_eq!(overall(&stages), Waiting);
    }

    #[test]
    fn no_agent_stage_can_launch_a_run_or_analyze_without_evidence() {
        let mut stages = stage_set();
        let policy = auto();
        let rules = gates(&policy);
        for expected in [2, 1, 1, 1, 0] {
            assert_eq!(rules.dispatch(&mut stages).len(), expected);
            for item in stages.iter_mut().filter(|s| s.status == Running) {
                item.finish(Completed, "saved");
            }
        }
        assert_eq!(overall(&stages), Completed);
        assert_eq!(stages[5].status, Pending);
        stages[5].run_id = Some(Uuid::now_v7());
        assert_eq!(rules.dispatch(&mut stages), [stages[5].id]);
        assert!(rules.dispatch(&mut stages).is_empty());
    }

    #[test]
    fn reservations_never_overdraw_a_small_budget() {
        let policy = auto();
        for limit in 1..20 {
            let mut stages = stage_set();
            let mut rules = gates(&policy);
            rules.max_turns = limit;
            rules.dispatch(&mut stages);
            assert!(stages.iter().map(|s| s.allowance).sum::<i32>() <= limit);
            stages[1].finish(Completed, "No suites found");
            stages[0].spent = 1;
            rules.used = 1;
            assert!(rules.dispatch(&mut stages).is_empty());
            stages[0].finish(Completed, "Found operations");
            for index in 2..5 {
                rules.dispatch(&mut stages);
                rules.used += stages[index].allowance;
                stages[index].finish(Completed, "Done");
                assert!(rules.used <= limit);
            }
        }
    }

    #[test]
    fn changing_scope_freezes_the_past_and_reopens_dependent_designs() {
        let mut stages = stage_set();
        for item in &mut stages {
            item.status = Completed;
            item.revision = "prior".into();
        }
        let old = stages.clone();
        stages[4].status = Running;
        assert!(reopen(&mut stages, Scope, "change").is_err());
        stages[4].status = Stopped;
        reopen(&mut stages, Scope, "change").unwrap();
        assert_eq!(stages[2].instruction, "change");
        for i in 0..2 {
            assert_eq!(stages[i].id, old[i].id);
            assert_eq!(stages[i].revision, "prior");
        }
        for i in 2..6 {
            assert_ne!(stages[i].id, old[i].id);
            assert_eq!(stages[i].attempt, 2);
            assert_eq!(stages[i].status, Pending);
            assert!(stages[i].revision.is_empty());
        }
    }

    #[test]
    fn withholding_existing_tests_uses_no_agent_turn() {
        let mut stages = stage_set();
        let policy = auto();
        let mut rules = gates(&policy);
        rules.inspect_tests = false;
        rules.parallel = 1;
        assert_eq!(rules.dispatch(&mut stages), [stages[0].id]);
        stages[0].finish(Completed, "done");
        assert_eq!(rules.dispatch(&mut stages), [stages[1].id]);
        assert_eq!(stages[1].allowance, 0);
    }
}
