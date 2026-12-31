//! Select bounded evidence for one authorized conversation. Never include a
//! checkout path, raw output directory, server configuration or control handle.

use super::{
    edits::{Proposal, Target},
    request::Message,
};
use airstrike_codex::Request;
use airstrike_discovery::redact;
use airstrike_repo::Repo;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

const INSTRUCTIONS: &str = include_str!("coordinator.md");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    pub reply: String,
    pub proposal: Proposal,
}

impl Answer {
    pub fn parse(data: Value) -> Result<Self> {
        let answer: Self = serde_json::from_value(data)?;
        ensure!(
            !answer.reply.trim().is_empty() && answer.reply.len() <= 16_384,
            "The Coordinator did not return a concise reply."
        );
        ensure!(
            answer.reply == redact(&answer.reply) && !answer.reply.contains('\0'),
            "The reply contains private or unsupported text."
        );
        if answer.proposal.target == Target::None {
            ensure!(
                answer.proposal.id.is_empty() && answer.proposal.changes.is_empty(),
                "An explanation cannot include an edit."
            );
        }
        Ok(answer)
    }
}

fn schema() -> Value {
    json!({
        "type":"object","additionalProperties":false,"required":["reply","proposal"],
        "properties":{
            "reply":{"type":"string"},
            "proposal":{
                "type":"object","additionalProperties":false,
                "required":["target","id","confirm","changes"],
                "properties":{
                    "target":{"type":"string","enum":["none","case","suite"]},
                    "id":{"type":"string"},"confirm":{"type":"boolean"},
                    "changes":{"type":"array","items":{
                        "type":"object","additionalProperties":false,"required":["field","action","value_json"],
                        "properties":{
                            "field":{"type":"string"},
                            "action":{"type":"string","enum":["set","remove"]},
                            "value_json":{"type":"string"}
                        }
                    }}
                }
            }
        }
    })
}

pub(super) fn request(
    message: &Message,
    project: Value,
    evidence: Value,
    history: Vec<Value>,
) -> Result<Request> {
    let data = json!({
        "product":project,
        "selection":{"page":message.page,"context":message.context},
        "evidence":evidence, "history":history,
        "current_message":message.message
    });
    let prompt = serde_json::to_string(&data)?;
    ensure!(
        prompt.len() <= 192 * 1024,
        "The selected evidence is too large. Select one smaller record."
    );
    ensure!(
        redact(&prompt) == prompt,
        "The selected evidence appears to contain credentials. Remove private values before requesting analysis."
    );
    let mut request = Request::new(INSTRUCTIONS, prompt).schema(schema());
    if let Some(image) = &message.image_data_url {
        request = request.image(image);
    }
    Ok(request)
}

/// Select only known report-free records by ID. A filter can select a view,
/// never a path. Read existing test metadata only if currently permitted.
pub(super) fn plan(
    repo: &Repo,
    revision: &str,
    view: &str,
    id: &str,
    inspect_tests: bool,
) -> Value {
    let (path, key) = match view {
        "questions" | "methods" | "implementations" => {
            return find(&airstrike_methods::catalog()[view], view, id);
        }
        "surfaces" | "files" | "symbols" => ("inventories/software.json", view),
        "upstream" if inspect_tests => ("inventories/existing.json", "suites"),
        "tests" | "companions" if inspect_tests => ("inventories/existing.json", view),
        "answers" => ("analysis/assessment.json", "answers"),
        "scope" => ("scope/plan.json", "obligations"),
        "maintenance" => ("analysis/maintenance.json", "proposals"),
        _ => ("analysis/assessment.json", "operations"),
    };
    let Some(record): Option<Value> = repo
        .read(revision, path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    else {
        return json!({"available":false});
    };
    json!({
        "source_revision":record["source_revision"],
        "summary":record["summary"], "budget":record["budget"],
        "count":record[key].as_array().map(Vec::len),
        "selected":find(&record[key], key, id),
        "gap_count":record["gaps"].as_array().map(Vec::len)
    })
}

fn find(items: &Value, kind: &str, id: &str) -> Value {
    let Some(items) = items.as_array() else {
        return Value::Null;
    };
    if id.is_empty() {
        return Value::Null;
    }
    items
        .iter()
        .find(|x| {
            let field = |k: &str| x[k].as_str().unwrap_or_default();
            match kind {
                "answers" => format!("{}/{}", field("question_id"), field("subject")) == id,
                "files" => field("path") == id,
                "suites" => format!("{}/{}", field("runner"), field("path")) == id,
                "symbols" => {
                    format!(
                        "{}:{}/{}/{}",
                        field("path"),
                        x["line"],
                        field("kind"),
                        field("name")
                    ) == id
                }
                "companions" => {
                    format!("{}:{}/{}", field("path"), x["line"], field("reference")) == id
                }
                "proposals" => {
                    // Match the full row key in Plan's maintenance review.
                    let Some(checks) = x["check_ids"].as_array() else {
                        return false;
                    };
                    let revision = x["revision"].to_string();
                    let mut parts = vec![field("case_id"), &revision, field("variant_id")];
                    parts.extend(checks.iter().filter_map(Value::as_str));
                    parts.extend([field("action"), field("reason")]);
                    parts.join("/") == id
                }
                _ => field("id") == id,
            }
        })
        .cloned()
        .unwrap_or_default()
}

pub(super) fn method(id: &str) -> Value {
    find(&airstrike_methods::catalog()["methods"], "methods", id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_not_an_edit_capability() {
        let mut answer = json!({"reply":"Select a case.","proposal":{"target":"none","id":"","confirm":false,"changes":[]}});
        assert!(Answer::parse(answer.clone()).is_ok());
        answer["proposal"]["changes"] = json!([{"field":"/title","action":"set","value_json":"1"}]);
        assert!(Answer::parse(answer.clone()).is_err());
        answer["proposal"]["target"] = json!("profile");
        assert!(Answer::parse(answer).is_err());
    }

    #[test]
    fn maintenance_matches_the_selected_proposal_within_a_case() {
        let rows = json!([
            {"case_id":"rename","revision":2,"variant_id":"editor","check_ids":[],"action":"Inspect","reason":"Unknown"},
            {"case_id":"rename","revision":2,"variant_id":"viewer","check_ids":["reply","state"],"action":"Compare","reason":"A/B"}
        ]);
        assert_eq!(
            find(
                &rows,
                "proposals",
                "rename/2/viewer/reply/state/Compare/A/B"
            ),
            rows[1]
        );
        assert_eq!(
            find(&rows, "proposals", "rename/2/editor/Inspect/Unknown"),
            rows[0]
        );
        assert!(find(&rows, "proposals", "rename").is_null());
    }

    #[test]
    fn plan_uses_record_identity_and_current_permissions() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir(&app).unwrap();
        let repo = Repo::open(&app, None, &tmp.path().join("product-tests")).unwrap();
        let head = repo.init().unwrap();
        let head = repo
            .commit(
                &head,
                "Analyst",
                "Inventory",
                &[airstrike_repo::Change::write(
                    "inventories/existing.json",
                    r#"{"tests":[{"id":"first"},{"id":"second"}]}"#,
                )],
            )
            .unwrap();
        let selected = plan(&repo, &head, "tests", "second", true);
        assert_eq!(selected["selected"], json!({"id":"second"}));
        assert_eq!(selected["count"], 2);
        assert!(
            !plan(&repo, &head, "tests", "second", false)
                .to_string()
                .contains("second")
        );
        assert!(
            !plan(&repo, &head, "../inventories/existing.json", "second", true)
                .to_string()
                .contains("second")
        );
    }

    #[test]
    fn credentials_in_a_case_cannot_enter_an_assignment() {
        let msg: Message = serde_json::from_value(
            json!({"id":uuid::Uuid::new_v4(),"page":"plan","context":{},"message":"Explain this"}),
        )
        .unwrap();
        assert!(request(&msg, json!({}), json!({"setup":"password=private"}), vec![]).is_err());
        assert!(request(&msg, json!({}), json!({"setup":"Create a record."}), vec![]).is_ok());
    }
}
