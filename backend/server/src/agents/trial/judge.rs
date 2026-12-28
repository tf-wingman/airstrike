use std::collections::BTreeSet;

use airstrike_model::{
    AgentRole, Assignment, Behavior, Expectation, Field, Grade, Observation, ObservationState,
    Plan, Step, Verdict,
};
use serde_json::{Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{deadline, grading, permitted};
use crate::agents::Agents;

impl Agents {
    /// Only checks selected by the planner can request a model. An outage or
    /// invalid grade leaves independent deterministic checks intact.
    pub async fn judge(
        &self,
        plan: &Plan,
        assignment: &Assignment,
        step: &Step,
        obs: &Observation,
        attempt_id: Uuid,
        cancel: CancellationToken,
    ) -> Vec<Grade> {
        if obs.state != ObservationState::Completed || obs.step != step.key {
            return Vec::new();
        }
        let deadline = deadline::remaining(step.timeout_ms, obs.duration_ms);
        let selected: BTreeSet<_> = assignment
            .checks
            .iter()
            .filter(|c| c.step == step.key)
            .map(|c| &c.behavior)
            .collect();
        let checks = plan.definition.behaviors.iter().filter(|b| {
            b.check.field == Field::Grade
                && selected.contains(&b.key)
                && b.action == step.action
                && step.behaviors.contains(&b.key)
                && matches!(b.expectation, Expectation::Allow | Expectation::Refuse)
        });
        let mut checks = checks.peekable();
        if checks.peek().is_none() || !permitted(plan, assignment, step, attempt_id) {
            return Vec::new();
        }
        let sample = grading::sample(obs);
        let mut grades = Vec::new();
        for behavior in checks {
            // Preserve even conflicting receipts for deterministic replay.
            let mut existing = obs
                .grades
                .iter()
                .filter(|g| g.behavior == behavior.key)
                .peekable();
            if existing.peek().is_some() {
                grades.extend(existing.cloned());
            } else {
                grades.push(
                    self.grade(plan, behavior, sample.as_ref(), deadline, &cancel)
                        .await,
                );
            }
        }
        grades
    }

    async fn grade(
        &self,
        plan: &Plan,
        behavior: &Behavior,
        sample: Option<&Value>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Grade {
        let check = &behavior.check;
        let mut grade = Grade {
            behavior: behavior.key.clone(),
            agent: check.judge.clone(),
            provisional: true,
            verdict: Verdict::Blocked,
            ..Default::default()
        };
        let Some(judge) = plan
            .definition
            .agents
            .iter()
            .find(|a| a.key == check.judge && a.role == AgentRole::Judge)
        else {
            grade.reason = "The planned Judge is unavailable".into();
            return grade;
        };
        grade.model = judge.model.clone();
        grade.effort = judge.effort.clone();
        if judge.disabled {
            grade.reason = "The planned Judge is disabled".into();
            return grade;
        }
        let Some(evidence) = sample else {
            grade.verdict = Verdict::Inconclusive;
            grade.reason = "No visible response or parsed data to grade".into();
            return grade;
        };
        if check.rubric.trim().is_empty() {
            grade.reason = "A semantic check requires a rubric".into();
            return grade;
        }
        let prompt = json!({"rubric": check.rubric, "evidence": evidence}).to_string();
        let result = deadline::invoke(deadline, cancel, |child| {
            self.isolated(plan.target_id, judge, grading::INSTRUCTIONS, &prompt, child)
        })
        .await;
        match result {
            Err(error) => {
                grade.verdict = if error.state() == ObservationState::Blocked {
                    Verdict::Blocked
                } else {
                    Verdict::Error
                };
                grade.reason = error.to_string();
            }
            Ok(reply) => {
                grade.model = reply.model;
                grade.effort = reply.effort.unwrap_or_default();
                match grading::parse(&reply.text, evidence) {
                    Ok(decision) => (grade.verdict, grade.reason, grade.citations) = decision,
                    Err(reason) => {
                        grade.verdict = Verdict::Error;
                        grade.reason = reason.into();
                    }
                }
            }
        }
        grade
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Agent, Matcher, PlannedCheck, TestCase};

    #[tokio::test]
    async fn only_grade_selected_responses_and_never_replace_a_receipt() {
        let service = Agents::new(Default::default(), Default::default());
        let step = Step {
            key: "answer".into(),
            behaviors: vec!["clarity".into()],
            ..Default::default()
        };
        let mut plan = Plan {
            target_id: Uuid::now_v7(),
            ..Default::default()
        };
        plan.definition.cases.push(TestCase {
            steps: vec![step.clone()],
            ..Default::default()
        });
        plan.definition.agents.push(Agent {
            key: "judge".into(),
            role: AgentRole::Judge,
            model: "preferred".into(),
            effort: "high".into(),
            ..Default::default()
        });
        plan.definition.behaviors.push(Behavior {
            key: "clarity".into(),
            check: Matcher {
                field: Field::Grade,
                judge: "judge".into(),
                rubric: "Is the answer clear?".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut obs = Observation {
            step: step.key.clone(),
            ..Default::default()
        };
        let mut assignment = Assignment::default();
        plan.assignments.push(assignment.clone());
        let attempt = Uuid::now_v7();
        let grade = async |plan: &Plan, assignment: &Assignment, obs: &Observation| {
            service
                .judge(
                    plan,
                    assignment,
                    &step,
                    obs,
                    attempt,
                    CancellationToken::new(),
                )
                .await
        };
        assert!(grade(&plan, &assignment, &obs).await.is_empty());
        let check = PlannedCheck {
            step: step.key.clone(),
            behavior: "clarity".into(),
            ..Default::default()
        };
        assignment.checks = vec![check.clone(), check];
        plan.assignments[0] = assignment.clone();
        let grades = grade(&plan, &assignment, &obs).await;
        assert_eq!(grades.len(), 1);
        assert_eq!(grades[0].verdict, Verdict::Inconclusive);
        obs.stdout = "a clear answer".into();
        let unavailable = grade(&plan, &assignment, &obs).await;
        assert_eq!(unavailable[0].verdict, Verdict::Blocked);
        assert!(unavailable[0].provisional);
        assert_eq!(unavailable[0].model, "preferred");
        assert_eq!(unavailable[0].effort, "high");
        plan.definition.agents[0].disabled = true;
        let disabled = grade(&plan, &assignment, &obs).await;
        assert_eq!(disabled[0].verdict, Verdict::Blocked);
        assert_eq!(disabled[0].model, "preferred");
        assert_eq!(disabled[0].effort, "high");
        assert!(disabled[0].reason.contains("disabled"));
        plan.definition.agents[0].disabled = false;
        obs.grades = grades;
        assert_eq!(grade(&plan, &assignment, &obs).await, obs.grades);
        plan.definition.behaviors[0].check.field = Field::Stdout;
        assert!(grade(&plan, &assignment, &obs).await.is_empty());
    }
}
