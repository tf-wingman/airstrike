use std::collections::BTreeSet;

use airstrike_core::execution::Work;
use airstrike_model::{
    Access, AgentRole, Assignment, Behavior, Expectation, Field, Grade, Observation,
    ObservationState, Plan, Step, Verdict,
};
use airstrike_storage::{Error, Result, Scope};
use serde_json::{Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
#[cfg(test)]
use uuid::Uuid;

use super::{deadline, grading, permitted};
use crate::agents::Agents;
use crate::dispatcher::{LEASE_SECONDS, agent_allowed};

impl Agents {
    /// Recheck authority for each turn. An earlier judge may have been
    /// running when the operator disabled a later one.
    pub(crate) async fn judge_leased<'a>(
        &self,
        plan: &'a Plan,
        assignment: &Assignment,
        step: &Step,
        obs: &Observation,
        (scope, work): (&Scope, &Work),
        cancel: CancellationToken,
    ) -> Result<Vec<Grade>> {
        if scope.target_id() != plan.target_id
            || work.assignment_key != assignment.key
            || work.step.key != step.key
        {
            return Err(Error::Forbidden);
        }
        let authorize = |key: &'a str| async move {
            scope.renew_lease(LEASE_SECONDS).await?;
            let current = scope.detail().await?;
            if current.target.archived || current.target.access < Access::Operator {
                return Err(Error::Forbidden);
            }
            // A durable abort may precede the in-memory cancellation signal.
            if !scope
                .dispatchable(work.run_id, work.job_id, work.attempt_id)
                .await?
            {
                return Ok(false);
            }
            Ok(agent_allowed(
                &plan.definition,
                &current.definition,
                key,
                AgentRole::Judge,
            ))
        };
        self.judge_if(plan, assignment, step, obs, (work, authorize), cancel)
            .await
    }

    /// Unit tests can exercise protocol fixtures without a running scheduler.
    #[cfg(test)]
    pub(super) async fn judge(
        &self,
        plan: &Plan,
        assignment: &Assignment,
        step: &Step,
        obs: &Observation,
        attempt_id: Uuid,
        cancel: CancellationToken,
    ) -> Vec<Grade> {
        let work = super::fixture(plan, assignment, step, attempt_id);
        self.judge_if(
            plan,
            assignment,
            step,
            obs,
            (&work, |_| std::future::ready(Ok(true))),
            cancel,
        )
        .await
        .expect("Static authorization cannot fail")
    }

    async fn judge_if<'a, F: Future<Output = Result<bool>>>(
        &self,
        plan: &'a Plan,
        assignment: &Assignment,
        step: &Step,
        obs: &Observation,
        (work, mut authorize): (&Work, impl FnMut(&'a str) -> F),
        cancel: CancellationToken,
    ) -> Result<Vec<Grade>> {
        if obs.state != ObservationState::Completed || obs.step != step.key {
            return Ok(Vec::new());
        }
        let deadline = deadline::remaining(step.timeout_ms, obs.duration_ms);
        let selected: BTreeSet<_> = assignment
            .checks
            .iter()
            .filter(|c| c.step == step.key)
            .map(|c| &c.behavior)
            .collect();
        let checks: Vec<_> = plan
            .definition
            .behaviors
            .iter()
            .filter(|b| {
                b.check.field == Field::Grade
                    && selected.contains(&b.key)
                    && b.action == step.action
                    && step.behaviors.contains(&b.key)
                    && matches!(b.expectation, Expectation::Allow | Expectation::Refuse)
            })
            .collect();
        if checks.is_empty() || !permitted(plan, assignment, step, work) {
            return Ok(Vec::new());
        }
        let sample = grading::sample(obs);
        let mut grades = Vec::new();
        for behavior in checks {
            // Preserve even conflicting receipts for deterministic replay.
            let count = grades.len();
            grades.extend(
                obs.grades
                    .iter()
                    .filter(|g| g.behavior == behavior.key)
                    .cloned(),
            );
            if grades.len() == count {
                let authorized = authorize(&behavior.check.judge).await?;
                grades.push(
                    self.grade(
                        plan,
                        behavior,
                        sample.as_ref(),
                        authorized,
                        deadline,
                        &cancel,
                    )
                    .await,
                );
            }
        }
        Ok(grades)
    }

    async fn grade(
        &self,
        plan: &Plan,
        behavior: &Behavior,
        sample: Option<&Value>,
        authorized: bool,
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
        if !authorized {
            grade.reason = "The Judge or this attempt is no longer authorized".into();
            return grade;
        }
        let Some(evidence) = sample else {
            grade.verdict = Verdict::Inconclusive;
            grade.reason = "No visible response or parsed data to grade".into();
            return grade;
        };
        if check.rubric.trim().is_empty() {
            grade.reason = "A semantic assertion requires a rubric".into();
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

    #[cfg(unix)]
    #[tokio::test]
    async fn a_revocation_between_checks_blocks_the_second_turn() -> anyhow::Result<()> {
        use crate::agents::{defaults, integration::Simulator};
        let simulator = Simulator::new()?;
        simulator.answer(r#"{"verdict":"pass","reason":"Clear","citations":["/stdout"]}"#)?;
        let target = Uuid::now_v7();
        let agents = simulator.service(target);
        let plan: Plan = serde_json::from_value(json!({
            "target_id":target,
            "definition":{
                "agents":defaults(),
                "cases":[{"key":"chat","steps":[{
                    "key":"reply","action":"answer","behaviors":["clarity","tone"],
                    "task":{"kind":"echo","text":"Thank you"}
                }]}],
                "behaviors":[
                    {"key":"clarity","action":"answer","check":{"field":"grade","judge":"judge","rubric":"Clear?"}},
                    {"key":"tone","action":"answer","check":{"field":"grade","judge":"judge","rubric":"Polite?"}}
                ]
            },
            "assignments":[{"case":"chat","checks":[
                {"step":"reply","behavior":"clarity"},{"step":"reply","behavior":"tone"}
            ]}]
        }))?;
        let obs = Observation {
            step: "reply".into(),
            stdout: "Thank you".into(),
            ..Default::default()
        };
        let mut calls = 0;
        let authorize = |key: &str| {
            assert_eq!(key, "judge");
            calls += 1;
            std::future::ready(Ok(calls == 1))
        };
        let work = crate::agents::trial::fixture(
            &plan,
            &plan.assignments[0],
            &plan.definition.cases[0].steps[0],
            Uuid::now_v7(),
        );
        let grades = agents
            .judge_if(
                &plan,
                &plan.assignments[0],
                &plan.definition.cases[0].steps[0],
                &obs,
                (&work, authorize),
                CancellationToken::new(),
            )
            .await?;
        assert_eq!(calls, 2);
        assert_eq!(grades[0].verdict, Verdict::Pass);
        assert_eq!(grades[1].verdict, Verdict::Blocked);
        assert_eq!(simulator.calls("turn/start")?.len(), 1);
        Ok(())
    }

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
