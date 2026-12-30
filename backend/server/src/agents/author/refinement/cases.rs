use airstrike_model::{Task, TestCase};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn preserve(current: &[TestCase], changes: &[TestCase]) -> Result<(), String> {
    let previous: BTreeMap<_, _> = current.iter().map(|c| (&c.key, c)).collect();
    for next in changes {
        if let Some(old) = previous.get(&next.key)
            && !retains_case(old, next)
        {
            return Err(format!(
                "Run requests preserve the steps, assertions and coverage of '{}'. Use /edit to change an inferred test case's scope.",
                old.key
            ));
        }
    }
    Ok(())
}

fn retains_case(old: &TestCase, new: &TestCase) -> bool {
    if old.disabled != new.disabled
        || old.when != new.when
        || old.hosts != new.hosts
        || old.labels != new.labels
        || old.claims != new.claims
        || old.exclusive != new.exclusive
        || (!old.build.is_empty() && old.build != new.build)
        || (!old.fixture.is_empty() && old.fixture != new.fixture)
        || !keeps(&old.requires, &new.requires)
    {
        return false;
    }

    // Zero uses the planner's defaults of one trial and all trials passing.
    // Adding samples must preserve both the sample count and the pass rate.
    let (old_count, old_min) = threshold(old);
    let (count, min) = threshold(new);
    if count < old_count || min * old_count < old_min * count {
        return false;
    }

    // Existing operations stay in order. A repair can add steps between
    // them, update a locator or add deterministic assertions to an existing step.
    let mut steps = new.steps.iter();
    old.steps.iter().all(|step| {
        steps.find(|s| s.key == step.key).is_some_and(|next| {
            step.action == next.action
                && step.parser == next.parser
                && keeps(&step.requires, &next.requires)
                && keeps(&step.behaviors, &next.behaviors)
                && retains_task(&step.task, &next.task)
        })
    })
}

fn keeps(old: &[String], new: &[String]) -> bool {
    if old.is_empty() || old == new {
        return true;
    }
    let keys: BTreeSet<_> = new.iter().collect();
    old.iter().all(|key| keys.contains(key))
}

fn threshold(case: &TestCase) -> (u64, u64) {
    let count = u64::from(case.trials.max(1));
    let min = if case.min_pass == 0 {
        count
    } else {
        u64::from(case.min_pass)
    };
    (count, min)
}

fn retains_task(old: &Task, new: &Task) -> bool {
    match (old, new) {
        // Replacing an adaptive action with a deterministic one is useful.
        (Task::Agent { .. }, _) => true,
        // An automatic retry must exercise the same operation on each
        // variant, even when the Host grants several different commands.
        (Task::Command { .. } | Task::CommandMap { .. }, _) => old == new,
        (Task::Browser { steps: before, .. }, Task::Browser { steps: after, .. }) => {
            let mut operations = after.iter();
            before.iter().all(|check| {
                operations.any(|op| {
                    check["op"] == op["op"]
                        && check["id"] == op["id"]
                        && (check["op"] == "fill" || check["value"] == op["value"])
                })
            })
        }
        _ => std::mem::discriminant(old) == std::mem::discriminant(new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Step;
    use serde_json::json;

    fn example() -> TestCase {
        TestCase {
            key: "greeting".into(),
            steps: vec![Step {
                key: "load".into(),
                action: "open".into(),
                behaviors: vec!["greeted".into()],
                task: Task::Http {
                    method: "GET".into(),
                    url: "https://example.org".into(),
                    body: String::new(),
                },
                ..Default::default()
            }],
            requires: vec!["setup".into()],
            trials: 3,
            min_pass: 2,
            ..Default::default()
        }
    }

    #[test]
    fn an_automatic_patch_can_add_checks_and_never_relax_the_threshold() {
        let old = example();
        let mut next = old.clone();
        next.steps[0].behaviors.push("fast".into());
        next.trials = 6;
        next.min_pass = 4;
        assert!(retains_case(&old, &next));
        for edit in [
            |c: &mut TestCase| c.steps.clear(),
            |c: &mut TestCase| {
                c.steps[0].behaviors.remove(0);
            },
            |c: &mut TestCase| c.requires.clear(),
            |c: &mut TestCase| c.min_pass = 3,
            |c: &mut TestCase| c.disabled = true,
            |c: &mut TestCase| {
                c.steps[0].task = Task::Agent {
                    agent: "driver".into(),
                    goal: "answer".into(),
                    rationale: "simplify".into(),
                }
            },
        ] {
            let mut changed = next.clone();
            edit(&mut changed);
            assert!(preserve(std::slice::from_ref(&old), &[changed]).is_err());
        }
        let all = TestCase {
            min_pass: 0,
            ..old.clone()
        };
        assert!(!retains_case(&all, &old));
        assert!(retains_case(&old, &all));
    }

    #[test]
    fn automatic_refinements_keep_fixed_commands_and_all_routes() {
        let fixed = |key: &str| Task::Command {
            command: key.into(),
        };
        let routed = |role, command| {
            serde_json::from_value(json!({"kind":"command_map", "routes":[
                {"when":{"role":["editor"]},"command":"save"},
                {"when":{"role":[role]},"command":command}
            ]}))
            .unwrap()
        };
        let map = routed("viewer", "preview");
        assert!(retains_task(&fixed("save"), &fixed("save")));
        assert!(retains_task(&map, &map));
        assert!(!retains_task(&fixed("save"), &fixed("preview")));
        assert!(!retains_task(&map, &fixed("save")));
        assert!(!retains_task(&fixed("save"), &map));
        assert!(!retains_task(&map, &routed("viewer", "save")));
        assert!(!retains_task(&map, &routed("guest", "preview")));
    }

    #[test]
    fn locator_repairs_keep_browser_assertions() {
        let browser = |steps| Task::Browser {
            url: "https://example.org".into(),
            steps,
            screenshot: false,
        };
        let check = |selector, value| json!({"op":"text","selector":selector,"value":value});
        let old = browser(vec![check("h1", "Hello")]);
        assert!(retains_task(&old, &browser(vec![check("h2", "Hello")])));
        assert!(!retains_task(&old, &browser(vec![check("h2", "Bye")])));
        assert!(!retains_task(&old, &browser(vec![])));
    }
}
