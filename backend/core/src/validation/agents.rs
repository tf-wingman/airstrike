use airstrike_model::{AgentRole, Comparison, Definition, Expectation, Field, Task};

use super::{index, limits};

pub(super) fn check(d: &Definition) -> Result<(), String> {
    let agents = index("agent", &d.agents, limits::AGENTS, |v| &v.key)?;
    for agent in &d.agents {
        if (!agent.disabled && agent.model.trim().is_empty())
            || agent.model.len() > 1024
            || agent.effort.len() > 1024
            || agent
                .model
                .chars()
                .chain(agent.effort.chars())
                .any(char::is_control)
        {
            return Err(format!("Invalid model or effort for agent '{}'", agent.key));
        }
    }
    // Disabling an agent should not require deleting the team's checks.
    // Availability and model support must be rechecked at dispatch.
    let has_role = |key: &str, role| agents.get(key).is_some_and(|a| a.role == role);
    for behavior in &d.behaviors {
        let m = &behavior.check;
        if m.field != Field::Grade
            || !matches!(
                behavior.expectation,
                Expectation::Allow | Expectation::Refuse
            )
        {
            continue;
        }
        if !has_role(&m.judge, AgentRole::Judge) || m.rubric.trim().is_empty() {
            return Err(format!(
                "Expected behavior '{}' needs a Judge agent and rubric",
                behavior.key
            ));
        }
        if m.comparison != Comparison::Equals || !matches!(m.value.as_str(), "" | "pass") {
            return Err(format!(
                "Expected behavior '{}' must compare a judge verdict to pass",
                behavior.key
            ));
        }
    }
    for case in &d.cases {
        for step in &case.steps {
            if let Task::Agent {
                agent,
                goal,
                rationale,
            } = &step.task
                && (!has_role(agent, AgentRole::TestDriver)
                    || goal.trim().is_empty()
                    || rationale.trim().is_empty())
            {
                return Err(format!(
                    "Agent task in case '{}' needs a Test Driver, goal and rationale",
                    case.key
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Agent, Behavior, Matcher, Step, TestCase};

    #[test]
    fn judge_and_driver_require_separate_roles_and_purposes() {
        let agent = |key: &str, role| Agent {
            key: key.into(),
            model: "local/model".into(),
            role,
            ..Default::default()
        };
        let mut d = Definition {
            agents: vec![
                agent("ask", AgentRole::TestDriver),
                agent("score", AgentRole::Judge),
            ],
            ..Default::default()
        };
        d.behaviors.push(Behavior {
            key: "clarity".into(),
            check: Matcher {
                field: Field::Grade,
                judge: "score".into(),
                rubric: "Reward a clear, actionable answer".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        d.cases.push(TestCase {
            key: "dialogue".into(),
            steps: vec![Step {
                task: Task::Agent {
                    agent: "ask".into(),
                    goal: "Ask a follow-up question".into(),
                    rationale: "Adapt to the answer".into(),
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        check(&d).unwrap();
        d.agents[1].disabled = true;
        check(&d).unwrap();
        d.behaviors[0].check.judge = "ask".into();
        assert!(check(&d).is_err());
        d.behaviors[0].check.judge = "score".into();
        d.behaviors[0].check.rubric.clear();
        assert!(check(&d).is_err());
        d.behaviors.clear();
        d.agents[0].role = AgentRole::Coordinator;
        assert!(check(&d).is_err());
        d.agents[0].role = AgentRole::TestDriver;
        if let Task::Agent { rationale, .. } = &mut d.cases[0].steps[0].task {
            rationale.clear();
        }
        assert!(check(&d).is_err());
    }
}
