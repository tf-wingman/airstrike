mod common;

use airstrike_model::{Access, Action, Definition, Host, Resource, SaveDefinition};
use airstrike_storage::{Command, Error};
use std::collections::BTreeMap;
use uuid::Uuid;

fn save(req: &SaveDefinition) -> anyhow::Result<Command> {
    Ok(Command::new("definition", Uuid::now_v7(), req)?)
}

#[tokio::test]
async fn definition_saves_recheck_the_role_before_writes_and_replay() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let owner = store.scope(actor.id, target.id);
    let user = common::actor(&store).await?;
    let author = store.scope(user.id, target.id);
    let grant = async |role| {
        let cmd = Command::new("membership", Uuid::now_v7(), &(user.id, role))?;
        owner.change_membership(&cmd, user.id, Some(role)).await
    };
    grant(Access::Owner).await?;
    author.authorize(Access::Owner).await?;
    let change = SaveDefinition {
        revision: target.revision,
        reason: "Proposed revision".into(),
        ..Default::default()
    };
    let cmd = save(&change)?;
    let save_as = |minimum| author.save_definition_as(&cmd, &change, minimum);
    grant(Access::Operator).await?;
    assert!(matches!(
        save_as(Access::Owner).await,
        Err(Error::Forbidden)
    ));
    assert_eq!(owner.revisions().await?.len(), 1);
    grant(Access::Owner).await?;
    let saved = save_as(Access::Owner).await?;
    assert_eq!(saved.target.revision, target.revision + 1);
    grant(Access::Operator).await?;
    assert!(matches!(
        save_as(Access::Owner).await,
        Err(Error::Forbidden)
    ));
    grant(Access::Viewer).await?;
    assert!(matches!(
        save_as(Access::Viewer).await,
        Err(Error::Forbidden)
    ));
    Ok(())
}

#[tokio::test]
async fn optimistic_edits_preserve_history_and_reject_operator_inventory_changes()
-> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let owner = store.scope(actor.id, target.id);
    let user = common::actor(&store).await?;
    let operator = store.scope(user.id, target.id);
    let access = Some(Access::Operator);
    let grant = Command::new("membership", Uuid::now_v7(), &(user.id, access))?;
    owner.change_membership(&grant, user.id, access).await?;
    let req = SaveDefinition {
        revision: 1,
        reason: "First draft".into(),
        definition: Definition {
            actions: vec![Action {
                key: "open".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    };
    let (a, b) = (save(&req)?, save(&req)?);
    let (one, two) = tokio::join!(
        operator.save_definition(&a, &req),
        operator.save_definition(&b, &req)
    );
    let (saved, cmd) = match (one, two) {
        (Ok(saved), Err(Error::Conflict(_))) => (saved, a),
        (Err(Error::Conflict(_)), Ok(saved)) => (saved, b),
        unexpected => panic!("unexpected concurrent edit results {unexpected:?}"),
    };
    assert_eq!(saved.target.revision, 2);
    assert_eq!(operator.save_definition(&cmd, &req).await?, saved);
    assert_eq!(owner.definition(1).await?, Definition::default());
    assert_eq!(owner.definition(2).await?, req.definition);
    assert_eq!(owner.revisions().await?[0].reason, req.reason);
    let mut req = SaveDefinition { revision: 2, ..req };
    req.definition.resources.push(Resource {
        key: "disk".into(),
        ..Default::default()
    });
    assert!(matches!(
        operator.save_definition(&save(&req)?, &req).await,
        Err(Error::Forbidden)
    ));
    req.definition.resources.clear();
    req.definition.hosts.push(Host {
        key: "builder".into(),
        ..Default::default()
    });
    assert!(matches!(
        operator.save_definition(&save(&req)?, &req).await,
        Err(Error::Forbidden)
    ));
    assert_eq!(owner.revisions().await?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn aliases_compete_for_one_dedication_and_failed_changes_roll_back() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let identity = Uuid::now_v7().to_string();
    let store = store.with_bindings(BTreeMap::from([
        ("local".into(), identity.clone()),
        ("alias".into(), identity),
    ]));
    let second = common::target(&store, &actor).await?;
    let (left, right) = (
        store.scope(actor.id, target.id),
        store.scope(actor.id, second.id),
    );
    let edit = |binding: &str| SaveDefinition {
        revision: 1,
        reason: "Enroll".into(),
        definition: Definition {
            hosts: vec![Host {
                key: "build".into(),
                binding: binding.into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    };
    let (one, two) = (edit("local"), edit("alias"));
    let (a, b) = (save(&one)?, save(&two)?);
    let result = tokio::join!(
        left.save_definition(&a, &one),
        right.save_definition(&b, &two)
    );
    let (winner, loser, saved, req, cmd) = match result {
        (Ok(saved), Err(Error::Conflict(_))) => (left, right, saved, two, b),
        (Err(Error::Conflict(_)), Ok(saved)) => (right, left, saved, one, a),
        unexpected => panic!("unexpected dedication results {unexpected:?}"),
    };
    assert_eq!(loser.detail().await?.target.revision, 1);
    winner.check_bindings(&saved.definition).await?;
    let drifted = store.clone().with_bindings(BTreeMap::from([(
        saved.definition.hosts[0].binding.clone(),
        "different resource".into(),
    )]));
    assert!(matches!(
        drifted
            .scope(actor.id, winner.target_id())
            .check_bindings(&saved.definition)
            .await,
        Err(Error::Conflict(_))
    ));
    let mut unrelated = SaveDefinition {
        revision: 2,
        reason: "Update notes".into(),
        definition: saved.definition.clone(),
    };
    unrelated.definition.hosts[0].notes = "Changed".into();
    assert!(matches!(
        drifted
            .scope(actor.id, winner.target_id())
            .save_definition(&save(&unrelated)?, &unrelated)
            .await,
        Err(Error::Conflict(_))
    ));
    winner.check_bindings(&saved.definition).await?;
    let release = SaveDefinition {
        revision: 2,
        reason: "Retire".into(),
        ..Default::default()
    };
    winner.save_definition(&save(&release)?, &release).await?;
    let acquired = loser.save_definition(&cmd, &req).await?;
    common::run(&store, &actor, &acquired.target).await?;
    assert!(matches!(
        loser.save_definition(&save(&release)?, &release).await,
        Err(Error::Conflict(_))
    ));
    loser.check_bindings(&acquired.definition).await?;
    Ok(())
}
