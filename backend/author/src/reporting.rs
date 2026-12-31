//! Prepare product-owned report layouts before execution. The agent supplies
//! presentation choices only. No report includes live agent instructions.
use std::collections::BTreeSet;

use airstrike_discovery::redact;
use airstrike_harness::{Output, Stage};
use airstrike_planner::Plan;
use airstrike_report::{DEFAULT_TEMPLATE, TEMPLATE_PATH, Template};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

fn layout_schema() -> Value {
    fn object(fields: Value) -> Value {
        let keys = fields.as_object().unwrap().keys().collect::<Vec<_>>();
        json!({"type":"object","required":keys,"properties":fields,"additionalProperties":false})
    }
    let text = json!({"type":"string"});
    let group = json!({"type":"string","enum":["suite","case","target","operation","outcome"]});
    object(json!({
        "summary":object(json!({"title":text,"group_by":group})),
        "report":object(json!({"title":text,"group_by":group,"columns":{"type":"array","items":{
            "type":"string","enum":["native_id","duration","target","operation","suite"]
        }}})),
        "log":object(json!({"title":text})),
        "duration_unit":{"type":"string","enum":["ms","s"]},
        "missing":text,
        "links":object(json!({"summary":text,"report":text,"log":text,"evidence":text}))
    }))
}

fn validate(mut layout: Value) -> Result<Template> {
    ensure!(
        layout.is_object()
            && layout.get("revision").is_none()
            && layout.get("schema_version").is_none(),
        "The writer cannot select report versions."
    );
    layout["revision"] = json!(1);
    layout["schema_version"] = json!(1);
    let raw = layout.to_string();
    ensure!(redact(&raw) == raw, "Remove credential-like report labels.");
    Template::parse(&raw)
}

/// Reuse an existing product profile exactly. A malformed user template is
/// a review item, never permission to replace their file.
pub async fn prepare(ctx: &Stage, plan: &Plan, out: &mut Output, reserve: usize) -> Result<()> {
    if ctx
        .list("templates")?
        .iter()
        .any(|path| path == TEMPLATE_PATH)
    {
        if Template::parse(&ctx.read(TEMPLATE_PATH)?).is_err() {
            out.gaps.push(format!(
                "{TEMPLATE_PATH} needs repair. The existing template was preserved."
            ));
        }
        return Ok(());
    }
    let active = plan.obligations.iter().filter(|o| o.selected);
    let suites: BTreeSet<_> = active.clone().map(|o| redact(&o.suite)).collect();
    let boundaries: BTreeSet<_> = active.map(|o| redact(&o.implementation)).collect();
    let attempted = ctx.remaining() > reserve;
    let answer = if attempted {
        ctx.ask(
            "report-layout",
            "Design one reusable layout for the product's Markdown and HTML summary, detailed report and log. Choose concise product-specific titles, grouping, distinct columns and time units based on the selected tasks and target types. Use short plain text labels only. Do not include results, opinions, actions, commands or markup.",
            &json!({"example":serde_json::from_str::<Value>(DEFAULT_TEMPLATE)?}),
            &json!({"tasks":suites,"implementations":boundaries}),
            &layout_schema(),
        ).await.and_then(validate)
    } else {
        Err(anyhow::anyhow!("No turns left for a custom report"))
    };
    ensure!(!ctx.stopped(), "Implementation stopped.");
    match answer {
        Ok(template) => out.put_json(TEMPLATE_PATH, &template)?,
        Err(error) if attempted && reserve == 0 => return Err(error),
        Err(_) => {
            out.gaps.push(
                "The product layout was unavailable. Review the standard report template.".into(),
            );
            out.files
                .insert(TEMPLATE_PATH.into(), DEFAULT_TEMPLATE.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validated_layout_cannot_set_its_version_or_change_the_verdict() {
        let mut template: Value = serde_json::from_str(DEFAULT_TEMPLATE).unwrap();
        assert!(validate(template.clone()).is_err());
        template.as_object_mut().unwrap().remove("revision");
        template.as_object_mut().unwrap().remove("schema_version");
        template["report"]["title"] = json!("Orders by target");
        assert_eq!(
            validate(template.clone()).unwrap().report.title,
            "Orders by target"
        );
        template["report"]["ignore"] = json!("failure");
        assert!(validate(template).is_err());
    }
}
