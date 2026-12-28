mod common;

use airstrike_model::Access;
use airstrike_storage::{Command, Error};
use uuid::Uuid;

#[tokio::test]
async fn cached_scopes_recheck_membership_and_one_owner_must_remain() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let user = common::actor(&store).await?;
    let owner = store.scope(actor.id, target.id);
    let other = store.scope(user.id, target.id);
    let change =
        |user, role: Option<Access>| Command::new("members", Uuid::now_v7(), &(user, role));
    assert!(matches!(other.detail().await, Err(Error::NotFound)));
    let viewer = Some(Access::Viewer);
    let promote = Some(Access::Owner);
    let grant = change(user.id, viewer)?;
    let members = owner.change_membership(&grant, user.id, viewer).await?;
    assert_eq!(members.len(), 2);
    assert_eq!(
        members,
        owner.change_membership(&grant, user.id, viewer).await?
    );
    assert_eq!(other.detail().await?.target.access, Access::Viewer);
    assert!(matches!(other.members().await, Err(Error::Forbidden)));
    assert!(matches!(
        other.acquire_lease(Uuid::now_v7(), 10).await,
        Err(Error::Forbidden)
    ));
    assert!(matches!(
        owner
            .change_membership(&change(actor.id, None)?, actor.id, None)
            .await,
        Err(Error::Conflict(_))
    ));
    owner
        .change_membership(&change(user.id, None)?, user.id, None)
        .await?;
    assert!(matches!(other.detail().await, Err(Error::NotFound)));
    owner
        .change_membership(&change(user.id, promote)?, user.id, promote)
        .await?;
    let members = owner
        .change_membership(&change(actor.id, None)?, actor.id, None)
        .await?;
    assert_eq!(members, other.members().await?);
    assert_eq!(members.len(), 1);
    assert!(matches!(owner.detail().await, Err(Error::NotFound)));
    assert_eq!(other.revisions().await?[0].actor, actor.name);
    Ok(())
}
