//! One isolated app-server turn per request. Only completed and validated
//! output can become a proposal. Partial deltas are never saved as a reply.

use super::{edits::Target, prompt, request::Message, save};
use crate::{App, Error, Project, Result, assets, runs};
use airstrike_codex::{Control, Event, Request};
use airstrike_discovery::redact;
use serde_json::{Value, json};
use tokio::{sync::mpsc, task::spawn_blocking};
use uuid::Uuid;

async fn assignment(
    app: &App,
    product: &Project,
    id: Uuid,
    base: &str,
    message: &Message,
) -> Result<Request> {
    let c = &message.context;
    let settings = &product.settings;
    let mut evidence = json!({});
    if message.page == "suites" || !c.case_id.is_empty() || !c.suite.is_empty() {
        let tree = assets::tree(app, product.id, Some(base)).await?;
        let case = tree.cases.iter().find(|case| case.id == c.case_id);
        let suite = tree.suites.iter().find(|suite| suite.id == c.suite);
        evidence["suite_count"] = json!(tree.suites.len());
        evidence["case_count"] = json!(tree.cases.len());
        evidence["suite"] = json!(suite);
        evidence["case"] = json!(case);
        if let Some(case) = case {
            evidence["accepted_revision"] = json!(tree.accepted.get(&case.id));
            evidence["diagnostics"] = json!(tree.diagnostics.get(&case.id));
            evidence["method"] = prompt::method(&case.method);
            evidence["bindings"] = json!(
                tree.bindings
                    .iter()
                    .filter(|b| b.case_id == case.id
                        && b.revision == case.revision
                        && (c.variant.is_empty() || b.variant_id == c.variant))
                    .collect::<Vec<_>>()
            );
        }
    }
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
    if let Some(run) = c.run {
        evidence["run"] = runs::chat_context(app, product.id, run).await?;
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
    mut control: mpsc::Receiver<Control>,
) -> Result<()> {
    let request = assignment(app, &product, id, &base, &message).await?;
    if control.try_recv().is_ok() {
        return Ok(());
    }
    let (sender, mut events) = mpsc::unbounded_channel();
    let turn = app
        .codex
        .run_controlled(request, Some(sender), Some(control));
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
