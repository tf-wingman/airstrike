//! Compile a Coordinator proposal against the same record the user viewed.
//! Components inside arrays use stable IDs, never display positions.

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    pub target: Target,
    pub id: String,
    pub confirm: bool,
    pub changes: Vec<Change>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Target {
    Case,
    Suite,
    None,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    field: String,
    action: Action,
    // A string encodes any JSON literal under the app-server's closed schema.
    value_json: String,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Set,
    Remove,
}

pub(super) struct Preview {
    pub value: Value,
    pub changes: Vec<Value>,
    pub confirm: bool,
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Proposal {
    /// No model-provided path, project identity or branch is accepted.
    pub fn path(&self, case: &str, suite: &str) -> Result<String> {
        ensure!(valid_id(&self.id), "Select an existing suite or case.");
        let folder = match self.target {
            Target::Case if case == self.id => "cases",
            Target::Suite if suite == self.id => "suites",
            _ => bail!("The proposed record is outside the original selection."),
        };
        Ok(format!("{folder}/{}.json", self.id))
    }

    pub fn preview(&self, mut value: Value, variant: &str, check: &str) -> Result<Preview> {
        ensure!(
            value["id"] == self.id,
            "The selected record has a different ID."
        );
        ensure!(
            (1..=32).contains(&self.changes.len()),
            "Request 1 to 32 field changes at a time."
        );
        if self.target == Target::Case && !variant.is_empty() {
            ensure!(
                value["variants"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["id"] == variant)),
                "The selected variant is unavailable."
            );
        }
        let mut confirm = self.confirm;
        let mut changes = Vec::new();
        for (index, change) in self.changes.iter().enumerate() {
            let field = &change.field;
            let parts: Vec<_> = field
                .strip_prefix('/')
                .unwrap_or_default()
                .split('/')
                .collect();
            ensure!(
                parts.iter().all(|id| valid_id(id)),
                "Use a field path with stable IDs."
            );
            ensure!(
                allowed(&self.target, &parts),
                "This field is outside the Coordinator's authority."
            );
            ensure!(
                !self.changes[..index]
                    .iter()
                    .any(|prior| { within(&prior.field, field) || within(field, &prior.field) }),
                "A change overlaps another change in this request."
            );
            // Appending a new item does not retarget edits to the selected
            // item. change_field rejects attempts to replace existing items.
            let append = change.action == Action::Set
                && matches!(
                    parts.as_slice(),
                    ["variants", _] | ["steps", _, "checks", _]
                );
            if let ["variants", id, ..] = parts.as_slice()
                && !append
            {
                ensure!(
                    variant.is_empty() || variant == *id,
                    "Select the intended variant first."
                );
            }
            if let ["steps", _, "checks", id, ..] | ["variants", _, "expected", id] =
                parts.as_slice()
                && !append
            {
                ensure!(
                    check.is_empty() || check == *id,
                    "Select the intended check first."
                );
            }

            let after = match change.action {
                Action::Set => Some(serde_json::from_str::<Value>(&change.value_json)?),
                Action::Remove => None,
            };
            let before = change_field(&mut value, &parts, after.clone())?;
            ensure!(
                before.is_some() || after.is_some(),
                "The selected field is absent."
            );
            if before == after {
                continue;
            }
            // The model can request extra confirmation, never waive it.
            confirm |= !variant.is_empty()
                && matches!(parts.as_slice(), ["steps", _, "checks", _, "expected"]);
            confirm |= needs_confirmation(&parts, before.as_ref(), after.as_ref());
            let absent = || json!({"$absent":true});
            changes.push(json!({
                "field":field,
                "before":before.unwrap_or_else(absent),
                "after":after.unwrap_or_else(absent)
            }));
        }
        ensure!(
            !changes.is_empty(),
            "The selected fields already have those values."
        );
        Ok(Preview {
            value,
            changes,
            confirm,
        })
    }
}

fn within(parent: &str, child: &str) -> bool {
    child
        .strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn allowed(target: &Target, path: &[&str]) -> bool {
    match target {
        Target::None => false,
        Target::Suite => matches!(
            path,
            ["title" | "purpose" | "boundary" | "setup" | "case_ids"]
        ),
        Target::Case => matches!(
            path,
            ["title"
                | "suite_id"
                | "guarantee"
                | "basis"
                | "risk"
                | "failure_check"
                | "open_questions"
                | "actor"
                | "operation"
                | "boundary"
                | "real_components"
                | "replacements"
                | "exclusions"
                | "method"
                | "implementation"
                | "parameters"
                | "setup"
                | "prerequisites"
                | "cleanup"]
                | ["variants" | "steps", _]
                | ["variants", _, "setup" | "required"]
                | ["variants", _, "inputs" | "expected", _]
                | [
                    "steps",
                    _,
                    "action"
                        | "actor"
                        | "operation"
                        | "inputs"
                        | "captures"
                        | "after"
                        | "timeout_ms"
                        | "control"
                        | "cleanup"
                ]
                | ["steps", _, "checks", _]
                | [
                    "steps",
                    _,
                    "checks",
                    _,
                    "observed"
                        | "comparison"
                        | "expected"
                        | "evidence"
                        | "required"
                        | "manual_by"
                        | "prohibited"
                        | "unit"
                        | "tolerance"
                ]
        ),
    }
}

fn needs_confirmation(path: &[&str], before: Option<&Value>, after: Option<&Value>) -> bool {
    let Some(after) = after else { return true };
    if after.as_str().is_some_and(|s| s.trim().is_empty()) {
        return true;
    }
    if let Some(Value::Array(old)) = before
        && old
            .iter()
            .any(|item| !after.as_array().is_some_and(|new| new.contains(item)))
    {
        return true;
    }
    matches!(
        path,
        ["method" | "implementation" | "parameters" | "suite_id"]
            | ["steps", _, "timeout_ms" | "cleanup"]
            | ["steps", _, "checks", _, "manual_by"]
    ) || (path.last() == Some(&"required") && after == false)
}

/// Walk an object field or an ID-addressed array item. A whole existing item
/// cannot be replaced. Its fields require separate, visible edits.
fn change_field(parent: &mut Value, path: &[&str], after: Option<Value>) -> Result<Option<Value>> {
    let (key, rest) = path.split_first().expect("validated nonempty field path");
    match parent {
        Value::Object(map) => {
            if rest.is_empty() {
                return Ok(match after {
                    Some(next) => map.insert((*key).to_owned(), next),
                    None => map.remove(*key),
                });
            }
            let next = map.entry(*key).or_insert_with(|| match *key {
                "steps" | "variants" | "checks" => json!([]),
                _ => json!({}),
            });
            change_field(next, rest, after)
        }
        Value::Array(items) => {
            let position = items.iter().position(|item| item["id"] == *key);
            match (position, rest.is_empty(), after) {
                (Some(i), false, next) => change_field(&mut items[i], rest, next),
                (Some(i), true, None) => Ok(Some(items.remove(i))),
                (None, true, Some(next)) if next["id"] == *key => {
                    items.push(next);
                    Ok(None)
                }
                _ => {
                    bail!("Select an existing item by ID or supply a new item with a matching ID.")
                }
            }
        }
        _ => bail!("The field does not match the selected description."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(field: &str, value: Value) -> Proposal {
        Proposal {
            target: Target::Case,
            id: "rename".into(),
            confirm: false,
            changes: vec![Change {
                field: field.into(),
                action: Action::Set,
                value_json: value.to_string(),
            }],
        }
    }

    fn record() -> Value {
        json!({
            "id":"rename","revision":3,"title":"Rename",
            "variants":[{"id":"V2","expected":{"reply":403}},{"id":"V1","expected":{"reply":200}}],
            "steps":[{"id":"request","checks":[{"id":"reply","required":true}]}]
        })
    }

    #[test]
    fn frozen_selection_resolves_ids_and_tracks_missing_versus_null() {
        let change = edit("/variants/V2/expected/reply", json!(401));
        assert_eq!(
            change.path("rename", "requests").unwrap(),
            "cases/rename.json"
        );
        let preview = change.preview(record(), "V2", "reply").unwrap();
        assert_eq!(preview.value["variants"][0]["expected"]["reply"], 401);
        assert_eq!(preview.value["variants"][1]["expected"]["reply"], 200);
        assert_eq!(
            preview.changes,
            [json!({"field":"/variants/V2/expected/reply","before":403,"after":401})]
        );
        assert!(!preview.confirm);
        assert!(change.preview(record(), "V1", "reply").is_err());
        assert!(change.preview(record(), "V2", "saved").is_err());
        assert!(change.preview(record(), "deleted", "reply").is_err());

        let preview = edit("/variants/V2/inputs/name", Value::Null)
            .preview(record(), "V2", "")
            .unwrap();
        assert_eq!(preview.changes[0]["before"], json!({"$absent":true}));
        assert!(preview.changes[0]["after"].is_null());
    }

    #[test]
    fn approval_cannot_expand_the_edit_boundary() {
        for field in [
            "/id",
            "/revision",
            "/fixtures",
            "/rules",
            "/scope",
            "/acceptance",
            "/obligation_ids",
            "/scripts/run",
            "/settings",
            "/steps/request/id",
            "/variants/0/expected/reply",
            "/variants",
            "/../title",
            "/steps/request",
        ] {
            let mut invalid = edit(field, json!("override"));
            invalid.confirm = true;
            assert!(invalid.preview(record(), "", "").is_err(), "{field}");
        }
        let mut request = edit("/title", json!("Other"));
        assert!(request.path("different", "rename").is_err());
        request.id = "../tests".into();
        assert!(request.path("../tests", "").is_err());
    }

    #[test]
    fn removing_items_and_weakening_checks_requires_confirmation() {
        let mut request = edit("/steps/request/checks/reply/required", json!(false));
        assert!(request.preview(record(), "", "").unwrap().confirm);
        request.changes[0].field = "/variants/V1".into();
        request.changes[0].action = Action::Remove;
        let preview = request.preview(record(), "", "").unwrap();
        assert!(preview.confirm);
        assert_eq!(preview.value["variants"].as_array().unwrap().len(), 1);
        assert_eq!(preview.changes[0]["before"]["id"], "V1");
        request.changes[0].field = "/variants/gone".into();
        assert!(request.preview(record(), "", "").is_err());
    }

    #[test]
    fn overlap_and_identity_replacements_are_rejected() {
        let mut request = edit("/variants/V3", json!({"id":"V3"}));
        let preview = request.preview(record(), "V2", "reply").unwrap();
        assert_eq!(preview.value["variants"][2]["id"], "V3");
        assert_eq!(preview.value["variants"][0], record()["variants"][0]);
        let new_check = edit("/steps/request/checks/saved", json!({"id":"saved"}));
        assert!(new_check.preview(record(), "V2", "reply").is_ok());
        assert!(
            edit("/variants/V1", json!({"id":"V1"}))
                .preview(record(), "V2", "reply")
                .is_err()
        );
        request
            .changes
            .extend(edit("/variants/V3/setup", json!("Prepare")).changes);
        assert!(request.preview(record(), "", "").is_err());
        assert!(
            edit("/variants/V3", json!({"id":"V4"}))
                .preview(record(), "", "")
                .is_err()
        );
        assert!(
            edit("/variants/V1", json!({"id":"V1"}))
                .preview(record(), "", "")
                .is_err()
        );
    }

    #[test]
    fn suite_membership_changes_preserve_the_visible_diff() {
        let mut p = edit("/case_ids", json!(["keep"]));
        p.target = Target::Suite;
        let preview = p
            .preview(json!({"id":"rename","case_ids":["keep","omit"]}), "", "")
            .unwrap();
        assert!(preview.confirm);
        assert_eq!(preview.changes[0]["before"], json!(["keep", "omit"]));
        assert_eq!(preview.changes[0]["after"], json!(["keep"]));
        assert!(p.path("rename", "other").is_err());
    }
}
