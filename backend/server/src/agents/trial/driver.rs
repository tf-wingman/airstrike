use airstrike_core::execution::Work;
use airstrike_model::{
    Agent, AgentRole, Assignment, Observation, ObservationState, Plan, Step, Task, digest,
};
use airstrike_providers::Reply;
use chrono::Utc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{deadline, permitted};
use crate::agents::{Agents, sanitize};

const INSTRUCTIONS: &str = "Perform one text interaction for the supplied goal.
Return only the visible response. Do not grade it or claim external actions.";

impl Agents {
    /// The dispatcher checks the active lease, attempt and current driver
    /// grant immediately before calling this method. A frozen plan alone
    /// cannot establish that the caller still has permission to run it.
    ///
    /// The response becomes a single text sample. It cannot certify that
    /// an external product action occurred or that a check passed.
    pub(crate) async fn drive_leased(
        &self,
        plan: &Plan,
        assignment: &Assignment,
        step: &Step,
        work: &Work,
        cancel: CancellationToken,
    ) -> Observation {
        let start = Instant::now();
        let deadline = deadline::remaining(step.timeout_ms, 0);
        let receipt = match driver(plan, step) {
            Some((agent, goal)) if permitted(plan, assignment, step, work) => {
                let turn = deadline::invoke(deadline, &cancel, |child| {
                    self.isolated(plan.target_id, agent, INSTRUCTIONS, goal, child)
                })
                .await;
                match turn {
                    Ok(reply) => sample(agent, work.attempt_id, reply),
                    Err(error) => Observation {
                        state: error.state(),
                        message: error.to_string(),
                        ..Default::default()
                    },
                }
            }
            _ => Observation {
                state: ObservationState::Blocked,
                message: "An enabled Test Driver and its accepted step are required".into(),
                ..Default::default()
            },
        };
        Observation {
            step: step.key.clone(),
            duration_ms: start.elapsed().as_millis() as u64,
            observed_at: Utc::now(),
            ..receipt
        }
    }

    #[cfg(test)]
    pub(super) async fn drive(
        &self,
        plan: &Plan,
        assignment: &Assignment,
        step: &Step,
        attempt_id: Uuid,
        cancel: CancellationToken,
    ) -> Observation {
        let work = super::fixture(plan, assignment, step, attempt_id);
        self.drive_leased(plan, assignment, step, &work, cancel)
            .await
    }
}

fn driver<'a>(plan: &'a Plan, step: &'a Step) -> Option<(&'a Agent, &'a str)> {
    let Task::Agent {
        agent,
        goal,
        rationale,
    } = &step.task
    else {
        return None;
    };
    if goal.trim().is_empty() || rationale.trim().is_empty() {
        return None;
    }
    let driver = plan
        .definition
        .agents
        .iter()
        .find(|a| a.key == *agent && a.role == AgentRole::TestDriver && !a.disabled)?;
    Some((driver, goal))
}

fn sample(agent: &Agent, attempt: Uuid, reply: Reply) -> Observation {
    if reply.text.trim().is_empty() || reply.text.len() > 64 * 1024 {
        return Observation {
            state: ObservationState::Error,
            message: "Driver response is empty or exceeds the 64 KiB evidence limit".into(),
            ..Default::default()
        };
    }
    let receipt = digest(&(attempt, agent.provider, &reply.thread, &reply.turn_id));
    let effort = reply.effort.as_deref().unwrap_or("unreported");
    Observation {
        state: ObservationState::Completed,
        exit_code: Some(0),
        stdout: reply.text,
        message: sanitize(&format!(
            "Driver {} · {} · effort {effort} · receipt {receipt}",
            agent.key, reply.model
        )),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Labels, TestCase};

    #[test]
    fn only_an_enabled_driver_can_receive_the_expanded_goal() {
        let mut plan = Plan {
            target_id: Uuid::now_v7(),
            ..Default::default()
        };
        let assignment = Assignment {
            case: "support".into(),
            config: Labels::from([("locale".into(), "fr".into())]),
            ..Default::default()
        };
        let mut step = Step {
            key: "question".into(),
            task: Task::Agent {
                agent: "driver".into(),
                goal: "Ask for clarification in {{locale}}".into(),
                rationale: "Vary the wording of an ambiguous request".into(),
            },
            ..Default::default()
        };
        plan.definition.cases.push(TestCase {
            key: assignment.case.clone(),
            steps: vec![step.clone()],
            ..Default::default()
        });
        plan.assignments.push(assignment.clone());
        plan.definition.agents.push(Agent {
            role: AgentRole::TestDriver,
            key: "driver".into(),
            ..Default::default()
        });
        let mut work = crate::agents::trial::fixture(&plan, &assignment, &step, Uuid::now_v7());
        assert!(!permitted(&plan, &assignment, &step, &work));
        step.task = airstrike_core::planner::expand(&step.task, &assignment.config).unwrap();
        assert!(permitted(&plan, &assignment, &step, &work));
        assert_eq!(
            driver(&plan, &step).unwrap().1,
            "Ask for clarification in fr"
        );
        step.timeout_ms = 1;
        assert!(!permitted(&plan, &assignment, &step, &work));
        work.step.timeout_ms = 1;
        assert!(!permitted(&plan, &assignment, &step, &work));
        plan.definition.agents[0].disabled = true;
        assert!(driver(&plan, &step).is_none());
        plan.definition.agents[0].disabled = false;
        plan.definition.agents[0].role = AgentRole::Judge;
        assert!(driver(&plan, &step).is_none());
    }
}
