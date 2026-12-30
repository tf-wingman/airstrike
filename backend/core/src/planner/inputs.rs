use super::{active_steps, expand};
use crate::validation::{validate_matcher, validate_task};
use airstrike_model::{Comparison, Field, Plan, Task};
use std::collections::BTreeMap;

// A placeholder checked against a representative value can still produce
// invalid numeric operands or oversized requests in specific configurations.
pub(super) fn validate(plan: &Plan) -> Result<(), String> {
    let cases: BTreeMap<_, _> = plan.definition.cases.iter().map(|c| (&c.key, c)).collect();
    let matchers: BTreeMap<_, _> = plan
        .definition
        .behaviors
        .iter()
        .filter(|b| {
            b.check.field != Field::Grade
                && b.check.comparison != Comparison::Matches
                && b.check.value.contains("{{")
        })
        .map(|b| (&b.key, &b.check))
        .collect();

    for job in &plan.assignments {
        let case = cases[&job.case];
        for index in active_steps(job, case) {
            let step = &case.steps[index];
            if parameterized(&step.task) {
                let result = expand(&step.task, &job.config).and_then(|t| validate_task(&t));
                result.map_err(|e| format!("{e} at step '{}' in case '{}'", step.key, case.key))?;
            }
        }
        for check in &job.checks {
            if let Some(matcher) = matchers.get(&check.behavior) {
                validate_matcher(matcher, &job.config)
                    .map_err(|e| format!("{e} in expected behavior '{}'", check.behavior))?;
            }
        }
    }
    Ok(())
}

fn parameterized(task: &Task) -> bool {
    match task {
        Task::CommandMap { .. } => true,
        Task::Echo { text, .. } => text.contains("{{"),
        Task::Agent { goal, .. } => goal.contains("{{"),
        Task::Http { url, body, .. } => {
            url.contains("{{")
                || body.contains("{{")
                || body.contains("\\u007b")
                || body.contains("\\u007B")
        }
        Task::Browser { url, steps, .. } => {
            url.contains("{{")
                || steps.iter().any(|step| {
                    step.get("value")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| s.contains("{{"))
                })
        }
        Task::Script { .. } | Task::Command { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::planner::compile;
    use airstrike_model::{LaunchScope, TargetDetail, Task};

    fn sample() -> TargetDetail {
        serde_json::from_value(serde_json::json!({
            "definition": {
                "dimensions":[{"key":"status","values":["200","invalid"]}],
                "actions":[{"key":"fetch"}],
                "behaviors":[{"key":"ok","action":"fetch","check":{"field":"http_status","value":"{{status}}"}}],
                "cases":[{"key":"page","steps":[{
                    "key":"request","action":"fetch","behaviors":["ok"],
                    "task":{"kind":"http","url":"https://example.org/status/{{status}}"}
                }]}]
            }
        })).unwrap()
    }

    #[test]
    fn check_only_concrete_selected_operands() {
        let detail = sample();
        let err = compile(&detail, &LaunchScope::default()).unwrap_err();
        assert!(err.contains("http_status"));
        let narrow = LaunchScope {
            when: [("status".into(), vec!["200".into()])].into(),
            ..Default::default()
        };
        assert_eq!(compile(&detail, &narrow).unwrap().assignments.len(), 1);
    }

    #[test]
    fn reject_oversized_expanded_tasks_before_dispatch() {
        let mut detail = sample();
        detail.definition.behaviors[0].check.value = "200".into();
        detail.definition.dimensions[0].values = vec!["x".repeat(1024)];
        let Task::Http { url, .. } = &mut detail.definition.cases[0].steps[0].task else {
            panic!()
        };
        url.push_str(&"{{status}}".repeat(8));
        let error = compile(&detail, &LaunchScope::default()).unwrap_err();
        assert!(error.contains("8 KiB"));
        assert!(error.contains("request"));
    }
}
