mod common;

use airstrike_model::{Access, RunSummary, SaveDefinition};
use airstrike_storage::{Command, Error};
use uuid::Uuid;

#[tokio::test]
async fn recent_history_is_bounded_but_an_older_run_can_be_selected() -> anyhow::Result<()> {
    let Some((store, actor, mut target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let initial = scope.chat_history(&[]).await?;
    assert!(initial.runs.is_empty());
    assert_eq!(initial.run_count, 0);
    assert_eq!(initial.revision_count, 1);
    assert_eq!(initial.selected_run, None);
    let mut summaries = Vec::new();
    for revision in 1..=24 {
        let change = SaveDefinition {
            revision,
            reason: format!("Change {revision}"),
            ..Default::default()
        };
        let cmd = Command::new("definition", Uuid::now_v7(), &change)?;
        target = scope.save_definition(&cmd, &change).await?.target;
        let run = common::run(&store, &actor, &target).await?;
        summaries.push(RunSummary::from(&run));
    }
    let recent = scope.chat_history(&[]).await?;
    assert_eq!(recent.run_count, 24);
    assert_eq!(recent.revision_count, 25);
    assert_eq!(recent.selected_run, Some(summaries[23].id));
    assert_eq!(recent.runs.len(), 8);
    assert!(recent.runs.iter().eq(summaries.iter().rev().take(8)));
    assert_eq!(recent.revisions.len(), 8);
    for (row, revision) in recent.revisions.iter().zip((18..=25).rev()) {
        assert_eq!(row.revision, revision);
        assert_eq!(row.reason, format!("Change {}", revision - 1));
        assert_eq!(row.actor, actor.name);
    }
    let requested = [Uuid::now_v7(), summaries[0].id, summaries[23].id];
    let pinned = scope.chat_history(&requested).await?;
    assert_eq!(pinned.selected_run, Some(summaries[0].id));
    assert_eq!(pinned.runs, recent.runs);
    assert_eq!(pinned.revisions, recent.revisions);
    Ok(())
}

#[tokio::test]
async fn explicit_foreign_runs_never_select_another_targets_history() -> anyhow::Result<()> {
    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let other = common::target(&store, &owner).await?;
    let foreign = common::run(&store, &owner, &other).await?;
    let local = common::run(&store, &owner, &target).await?;
    let actor = common::actor(&store).await?;
    let viewer = store.scope(actor.id, target.id);
    let admin = store.scope(owner.id, target.id);
    let grant = Command::new("grant", Uuid::now_v7(), &actor.id)?;
    admin
        .change_membership(&grant, actor.id, Some(Access::Viewer))
        .await?;
    let history = viewer.chat_history(&[foreign.id]).await?;
    assert_eq!(history.selected_run, None);
    assert_eq!(history.run_count, 1);
    assert_eq!(history.runs, [RunSummary::from(&local)]);
    assert_eq!(history.revision_count, 1);
    let mixed = viewer.chat_history(&[foreign.id, local.id]).await?;
    assert_eq!(mixed.selected_run, Some(local.id));
    assert!(matches!(
        store
            .scope(actor.id, other.id)
            .chat_history(&[foreign.id])
            .await,
        Err(Error::NotFound)
    ));
    let revoke = Command::new("revoke", Uuid::now_v7(), &actor.id)?;
    admin.change_membership(&revoke, actor.id, None).await?;
    assert!(matches!(
        viewer.chat_history(&[]).await,
        Err(Error::NotFound)
    ));
    Ok(())
}
