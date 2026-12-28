mod common;

use airstrike_core::{execution, planner, programs};
use airstrike_model::{LaunchScope, SaveDefinition};
use airstrike_storage::{Command, Error};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn a_launched_campaign_keeps_its_parser_after_a_target_clone_is_edited() -> anyhow::Result<()>
{
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let store = store.with_bindings([("local".into(), Uuid::now_v7().to_string())].into());
    let scope = store.scope(actor.id, target.id);
    let release = programs::catalog();
    let parser = release
        .roles
        .iter()
        .find(|r| r.key == "result_parser")
        .unwrap();
    let save = |request: &SaveDefinition| Command::new("definition", Uuid::now_v7(), request);
    let mut request = SaveDefinition {
        revision: target.revision,
        reason: "Clone the default parser for a simple campaign".into(),
        definition: serde_json::from_value(json!({
            "hosts":[{"key":"host","binding":"local","test":true}],
            "resources":[{"key":"disk","kind":"volume","hosts":["host"],"capacity":1}],
            "dimensions":[{"key":"locale","values":["en"]}],
            "actions":[{"key":"generate"}],
            "behaviors":[{"key":"output","action":"generate","expectation":"allow",
                "check":{"field":"stdout","comparison":"equals","value":"ok"}}],
            "agents":[{"key":"guide","role":"coordinator","provider":"codex","model":"test"}],
            "programs":[{"key":"custom","parent":parser.key,"kind":"parser",
                "content":parser.content,"active":true}],
            "cases":[{"key":"basic","hosts":["host"],"claims":{"disk":1},
                "steps":[{"key":"run","action":"generate","behaviors":["output"],"parser":"custom",
                    "task":{"kind":"echo","text":"ok"}}]}],
            "campaigns":[{"key":"smoke","cases":["basic"],"behaviors":["output"]}]
        }))?,
    };
    programs::validate_programs(&request.definition).map_err(anyhow::Error::msg)?;
    let saved = scope.save_definition(&save(&request)?, &request).await?;
    assert_eq!(scope.detail().await?, saved);
    let launch = LaunchScope {
        campaign: "smoke".into(),
        ..Default::default()
    };
    let plan = planner::compile(&saved, &launch).map_err(anyhow::Error::msg)?;
    let run = execution::create(plan, &actor.name).map_err(anyhow::Error::msg)?;
    let start = Command::new("run", Uuid::now_v7(), &run.plan.digest)?;
    scope
        .create_run(&start, saved.target.revision, &run)
        .await?;

    request.revision = saved.target.revision;
    request.reason = "Parse JSON for future runs".into();
    request.definition.programs[0].content = r#"{"format":"json"}"#.into();
    programs::validate_programs(&request.definition).map_err(anyhow::Error::msg)?;
    let edited = scope.save_definition(&save(&request)?, &request).await?;
    assert_eq!(scope.run(run.id).await?.plan.definition, saved.definition);
    assert_eq!(
        scope.definition(saved.target.revision).await?,
        saved.definition
    );
    assert_ne!(edited.definition.programs, saved.definition.programs);
    assert_eq!(programs::catalog(), release);

    // The database also rejects an attempted core override if validation
    // is inadvertently bypassed by a trusted server call.
    request.revision = edited.target.revision;
    request.definition.programs[0].key = "test_executor".into();
    request.definition.cases[0].steps[0].parser = "test_executor".into();
    assert!(programs::validate_programs(&request.definition).is_err());
    assert!(matches!(
        scope.save_definition(&save(&request)?, &request).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(scope.detail().await?, edited);
    Ok(())
}
