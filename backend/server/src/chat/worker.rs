//! One isolated app-server turn per request. Only completed and validated
//! output can become a proposal. Partial deltas are never saved as a reply.

use super::{
    edits::Target,
    prompt,
    request::{Context, Message},
    save,
};
use crate::{App, Error, Project, Result, assets};
use airstrike_codex::{Control, Event, Request};
use airstrike_discovery::redact;
use serde_json::{Value, json};
use tokio::{sync::mpsc, task::spawn_blocking};
use uuid::Uuid;

fn suite_evidence(tree: &assets::Tree, c: &Context) -> Value {
    let case = tree.cases.iter().find(|case| case.id == c.case_id);
    let suite = tree.suites.iter().find(|suite| suite.id == c.suite);
    let mut evidence = json!({
        "suite_count":tree.suites.len(), "case_count":tree.cases.len(),
        "procedure_count":tree.procedures.len(), "suite":suite, "case":case
    });
    let mut executable = case;
    if let Some(case) = case {
        evidence["accepted_revision"] = json!(tree.accepted.get(&case.id));
        evidence["diagnostics"] = json!(tree.diagnostics.get(&case.id));
    } else if c.case_id.is_empty()
        && c.suite.is_empty()
        && c.filters
            .get("view")
            .is_some_and(|view| view == "procedures")
        && let Some(procedure) = tree.procedures.iter().find(|p| p.id == c.object_id)
    {
        // A stale procedure can be inspected even when its source pins no
        // longer resolve. Never substitute the current source case.
        let id = procedure.execution_id();
        executable = tree
            .journeys
            .iter()
            .find(|j| j.id == id && j.revision == procedure.revision);
        evidence["procedure"] = json!(procedure);
        evidence["journey"] = json!(executable);
        evidence["diagnostics"] = json!(tree.diagnostics.get(&id));
    }
    if let Some(item) = executable {
        evidence["method"] = prompt::method(&item.method);
        evidence["bindings"] = json!(
            tree.bindings
                .iter()
                .filter(|b| b.case_id == item.id
                    && b.revision == item.revision
                    && (c.variant.is_empty() || b.variant_id == c.variant))
                .collect::<Vec<_>>()
        );
    }
    evidence
}

async fn assignment(
    app: &App,
    product: &Project,
    id: Uuid,
    base: &str,
    message: &Message,
    selected_run: Option<Value>,
) -> Result<Request> {
    let c = &message.context;
    let settings = &product.settings;
    let mut evidence = if message.page == "suites" || !c.case_id.is_empty() || !c.suite.is_empty() {
        let tree = assets::tree(app, product.id, Some(base)).await?;
        suite_evidence(&tree, c)
    } else {
        json!({})
    };
    if message.page == "plan" {
        let repo = product.repo.clone();
        let revision = base.to_owned();
        let view = c.filters.get("view").cloned().unwrap_or_default();
        let selected = c.object_id.clone();
        let inspect = settings.inspect_tests;
        evidence["plan"] =
            spawn_blocking(move || prompt::plan(&repo, &revision, &view, &selected, inspect))
                .await?;
    }
    if let Some(run) = selected_run {
        evidence["run"] = run;
    }
    let mut history = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('message',message,'reply',reply,'status',status,
            'path',path,'revision',coalesce(saved_revision,base_revision))
         FROM coordinator.turn
         WHERE project_id=$1 AND account_id=$2 AND id<$3 AND status IN ('answered','applied')
         ORDER BY created_at DESC,id DESC LIMIT 6",
    )
    .bind(product.id)
    .bind(app.account_id)
    .bind(id)
    .fetch_all(&app.db)
    .await?;
    // Omit entire old exchanges when necessary, never part of a selected case.
    let mut bytes = 0;
    history.retain(|turn| {
        bytes += turn.to_string().len();
        bytes <= 32 * 1024
    });
    history.reverse();
    let project = json!({
        "id":product.id,"name":settings.name,"test_revision":base,
        "targets":settings.targets,"budget":settings.budget,
        "exclusions":settings.exclude,"existing_test_access":settings.inspect_tests
    });
    Ok(prompt::request(message, project, evidence, history)?)
}

pub(super) fn public_error(err: &Error) -> String {
    redact(&err.to_string())
        .replace('\0', "")
        .chars()
        .take(800)
        .collect()
}

pub(super) async fn run(
    app: &App,
    product: Project,
    id: Uuid,
    base: String,
    message: Message,
    selected_run: Option<Value>,
    mut control: mpsc::Receiver<Control>,
) -> Result<()> {
    let request = assignment(app, &product, id, &base, &message, selected_run).await?;
    if control.try_recv().is_ok() {
        return Ok(());
    }
    let (sender, mut events) = mpsc::unbounded_channel();
    let client = app
        .codex
        .clone()
        .named(&format!("{} · Coordinator · {id}", product.settings.name));
    let turn = client.run_controlled(request, Some(sender), Some(control));
    // Drain model changes even when the provider closes the turn in the same
    // packet. A rerouted or interrupted turn cannot become an edit.
    let record = async {
        while let Some(event) = events.recv().await {
            match event {
                Event::Started {
                    thread_id,
                    turn_id,
                    model,
                } => {
                    sqlx::query(
                        "UPDATE coordinator.turn SET thread_id=$2,turn_id=$3,model=$4,
                        updated_at=now(),reply='Reviewing the selected records.'
                        WHERE id=$1 AND status='pending'",
                    )
                    .bind(id)
                    .bind(thread_id)
                    .bind(turn_id)
                    .bind(model)
                    .execute(&app.db)
                    .await?;
                }
                Event::Rerouted { model } => {
                    sqlx::query(
                        "UPDATE coordinator.turn SET model=$2,updated_at=now()
                        WHERE id=$1 AND status='pending'",
                    )
                    .bind(id)
                    .bind(model)
                    .execute(&app.db)
                    .await?;
                }
                _ => {}
            }
        }
        Ok::<_, sqlx::Error>(())
    };
    let (reply, recorded) = tokio::join!(turn, record);
    recorded?;
    let reply = reply?;
    let answer = prompt::Answer::parse(
        reply
            .json
            .ok_or_else(|| Error::bad("Missing Coordinator reply."))?,
    )?;
    let (status, path, changes, proposal) = if answer.proposal.target == Target::None {
        ("answered", String::new(), json!([]), None)
    } else {
        let proposal = answer.proposal;
        spawn_blocking(move || -> Result<_> {
            let (path, preview) = save::prepare(&product.repo, &message.context, &proposal)?;
            let status = if preview.confirm {
                "confirmation"
            } else {
                "proposed"
            };
            Ok((status, path, json!(preview.changes), Some(json!(proposal))))
        })
        .await??
    };
    sqlx::query(
        "UPDATE coordinator.turn SET status=$2,reply=$3,path=$4,changes=$5,proposal=$6,
            model=$7,thread_id=$8,turn_id=$9,updated_at=now()
         WHERE id=$1 AND status='pending'",
    )
    .bind(id)
    .bind(status)
    .bind(answer.reply)
    .bind(path)
    .bind(changes)
    .bind(proposal)
    .bind(reply.model)
    .bind(reply.thread_id)
    .bind(reply.turn_id)
    .execute(&app.db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedure_context_keeps_source_cases_separate_and_surfaces_stale_pins() {
        let case =
            airstrike_cases::Case::parse(include_str!("../../../cases/src/rename.json")).unwrap();
        let procedure: airstrike_cases::Procedure = serde_json::from_value(json!({
            "schema_version":1,"id":"denial","revision":2,"title":"Refuse a rename",
            "interface":"API","outcome":"Refused","setup":"Seed records","cleanup":"Delete records",
            "steps":[{"case_id":"rename","revision":3,"variant_id":"viewer","step_id":"request",
                "before":"ready","after":"refused"}]
        }))
        .unwrap();
        let id = procedure.execution_id();
        let mut tree = assets::Tree::default();
        tree.cases.push(case);
        tree.journeys
            .push(procedure.execution_case(&tree.cases).unwrap());
        tree.procedures.push(procedure);
        let mut context = Context {
            object_id: "denial".into(),
            ..Default::default()
        };
        assert!(suite_evidence(&tree, &context)["procedure"].is_null());
        context.filters.insert("view".into(), "procedures".into());
        let evidence = suite_evidence(&tree, &context);
        assert_eq!(evidence["procedure"]["steps"][0]["variant_id"], "viewer");
        assert_eq!(evidence["journey"]["id"], id);
        assert!(evidence["case"].is_null() && !evidence.to_string().contains("editor"));

        tree.journeys.clear();
        tree.diagnostics.insert(
            id,
            vec![airstrike_cases::Diagnostic {
                path: "steps".into(),
                message: "Missing revision 3.".into(),
                blocking: false,
            }],
        );
        let evidence = suite_evidence(&tree, &context);
        assert_eq!(evidence["procedure"]["id"], "denial");
        assert!(evidence["journey"].is_null());
        assert_eq!(evidence["diagnostics"][0]["message"], "Missing revision 3.");
    }
}
