//! An explicit authoring or review request receives the matrix changes since
//! the chosen Target revision, independently of any sampled definitions.
use super::Mode;
use airstrike_model::{
    AgentRole, Definition, Labels, MatrixChange, Step, TestCase, matrix_changes,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct Window {
    from: i32,
    offset: usize,
}

pub(super) fn request(
    role: AgentRole,
    mode: Mode,
    revision: i32,
    prompt: &str,
) -> Result<(Option<Window>, &str), String> {
    if !matches!(mode, Mode::Edit | Mode::Review)
        || !matches!(
            role,
            AgentRole::Coordinator | AgentRole::CaseAuthor | AgentRole::Specification
        )
    {
        return Ok((None, prompt));
    }
    let mut from = revision - 1;
    let mut offset = 0;
    let mut rest = prompt;
    if rest.split_whitespace().next() == Some("--since") {
        let invalid = "Use --since followed by an earlier positive Target revision and a request.";
        let (_, suffix) = rest.split_once(char::is_whitespace).ok_or(invalid)?;
        let (number, text) = suffix
            .trim_start()
            .split_once(char::is_whitespace)
            .ok_or(invalid)?;
        from = number.parse().map_err(|_| invalid)?;
        if from < 1 || from >= revision {
            return Err(invalid.into());
        }
        rest = text.trim_start();
        if rest.split_whitespace().next() == Some("--offset") {
            let invalid = "Use --offset followed by a change offset and a request.";
            let (_, suffix) = rest.split_once(char::is_whitespace).ok_or(invalid)?;
            let (number, text) = suffix
                .trim_start()
                .split_once(char::is_whitespace)
                .ok_or(invalid)?;
            offset = number.parse().map_err(|_| invalid)?;
            rest = text.trim_start();
        }
        if rest.is_empty() {
            return Err(invalid.into());
        }
    }
    Ok(((from > 0).then_some(Window { from, offset }), rest))
}

fn within(test: &TestCase, config: &Labels) -> bool {
    test.when
        .iter()
        .all(|(key, values)| config.get(key).is_some_and(|v| values.contains(v)))
        && config
            .get("host")
            .is_none_or(|h| test.hosts.is_empty() || test.hosts.contains(h))
}

impl Window {
    pub(super) async fn load(
        self,
        scope: &airstrike_storage::Scope,
        revision: i32,
        definition: &Definition,
    ) -> Result<Value, String> {
        let previous = scope
            .definition(self.from)
            .await
            .map_err(|e| e.to_string())?;
        self.describe(&previous, definition, revision)
    }

    fn describe(
        self,
        before: &Definition,
        after: &Definition,
        revision: i32,
    ) -> Result<Value, String> {
        let changes = matrix_changes(before, after);
        if self.offset > changes.len() {
            return Err("The offset is beyond the matrix changes in these revisions.".into());
        }
        let mut steps = BTreeMap::<&str, Vec<(&TestCase, &Step)>>::new();
        for test in &after.cases {
            for step in &test.steps {
                steps.entry(&step.action).or_default().push((test, step));
            }
        }
        let rules: BTreeMap<_, _> = after
            .behaviors
            .iter()
            .map(|b| (b.key.as_str(), b.action.as_str()))
            .collect();
        let mut entries = Vec::new();
        let mut remaining = 32 * 1024;
        let mut work = 50_000usize;
        for change in changes.iter().skip(self.offset).take(128) {
            let mut value = json!(change);
            if let MatrixChange::Cell { column, config, .. } = change {
                let behavior = column.strip_prefix("behavior:");
                let action = column
                    .strip_prefix("action:")
                    .or_else(|| rules.get(behavior?).copied());
                let mut candidates = Vec::new();
                let mut limited = false;
                for &(test, step) in action.and_then(|k| steps.get(k)).into_iter().flatten() {
                    if candidates.len() == 16 || work == 0 {
                        limited = true;
                        break;
                    }
                    work -= 1;
                    if !within(test, config)
                        || behavior.is_some_and(|key| !step.behaviors.iter().any(|b| b == key))
                    {
                        continue;
                    }
                    candidates
                        .push(json!({"case":test.key,"step":step.key,"disabled":test.disabled}));
                }
                value["candidate_steps"] = json!(candidates);
                if limited {
                    value["steps_truncated"] = json!(true);
                }
            }
            let cost = value.to_string().len() + 1;
            if cost > remaining {
                if entries.is_empty() {
                    entries.push(json!({"omitted":"Change too large for chat. Inspect this revision directly."}));
                }
                break;
            }
            remaining -= cost;
            entries.push(value);
        }
        let end = self.offset + entries.len();
        Ok(json!({
            "from_revision":self.from,"revision":revision,"offset":self.offset,
            "total":changes.len(),"changes":entries,"next_offset":(end<changes.len()).then_some(end),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_authoring_and_review_requests_select_a_revision_range() {
        let role = AgentRole::CaseAuthor;
        let (range, request_text) = request(
            role,
            Mode::Edit,
            6,
            "--since 3 --offset 2 update save tests",
        )
        .unwrap();
        assert_eq!(request_text, "update save tests");
        let range = range.unwrap();
        assert_eq!((range.from, range.offset), (3, 2));
        assert_eq!(
            request(role, Mode::Edit, 6, "update")
                .unwrap()
                .0
                .unwrap()
                .from,
            5
        );
        assert!(
            request(role, Mode::Chat, 6, "--since 2 summary")
                .unwrap()
                .0
                .is_none()
        );
        assert!(
            request(role, Mode::Review, 1, "review")
                .unwrap()
                .0
                .is_none()
        );
        for invalid in [
            "--since 0 test",
            "--since 6 test",
            "--since 1",
            "--since 1 --offset -2 test",
        ] {
            assert!(request(role, Mode::Edit, 6, invalid).is_err());
        }
    }

    #[test]
    fn author_handoff_includes_current_step_candidates_that_match_the_coordinate() {
        let mut before = Definition::default();
        before.matrices=serde_json::from_value(json!([
            {"key":"test","dimensions":["os"],"columns":["action:open"],"product":{"default":"required"}}
        ])).unwrap();
        let mut after = before.clone();
        for (key, value) in [
            ("shared", None),
            ("mac", Some("mac")),
            ("linux", Some("linux")),
        ] {
            let mut test = TestCase {
                key: key.into(),
                steps: vec![Step {
                    key: "try".into(),
                    action: "open".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            if let Some(os) = value {
                test.when.insert("os".into(), vec![os.into()]);
            }
            after.cases.push(test);
        }
        let p = after.matrices[0].product.as_mut().unwrap();
        for n in 0..200 {
            let os = if n == 0 {
                "linux".to_owned()
            } else {
                format!("os{n:03}")
            };
            p.set_intent(
                &Labels::from([("os".into(), os)]),
                "action:open",
                Some(airstrike_model::CellIntent::Off),
            );
        }
        let window = Window { from: 3, offset: 0 };
        let first = window.describe(&before, &after, 5).unwrap();
        assert_eq!(first["total"], 200);
        assert!(first.to_string().len() < 33 * 1024);
        let steps = &first["changes"][0]["candidate_steps"];
        assert_eq!(steps.as_array().unwrap().len(), 2);
        assert_eq!(steps[0]["case"], "shared");
        assert_eq!(steps[1]["case"], "linux");
        let offset = first["next_offset"].as_u64().unwrap() as usize;
        let next = Window { offset, ..window }
            .describe(&before, &after, 5)
            .unwrap();
        assert_eq!(next["changes"][0]["config"]["os"], format!("os{offset:03}"));
    }
}
