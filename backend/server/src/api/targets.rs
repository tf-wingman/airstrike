//! A principal sees only Targets with a current membership. Creating a Target
//! and granting an existing principal access are separate operations.

use super::{
    Result,
    input::{Input, Key},
};
use crate::{agents, service::Service};
use airstrike_model::*;
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, put},
};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets", get(list).post(create))
        .route("/targets/{target}", get(detail).patch(update))
        .route("/targets/{target}/members", get(members))
        .route("/targets/{target}/members/{principal}", put(grant))
}

async fn list(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
) -> Result<Json<Vec<Target>>> {
    Ok(Json(server.store.targets(me.id).await?))
}

fn validate(name: &str, description: &str, source: &str, revision: &str) -> Result<()> {
    if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return Err(
            Error::Invalid("A Target needs a printable name of up to 256 bytes".into()).into(),
        );
    }
    if source.len() > 4096
        || revision.len() > 1024
        || description.len() > 16384
        || source.chars().chain(revision.chars()).any(char::is_control)
        || description.contains('\0')
    {
        return Err(
            Error::Invalid("Check Target metadata lengths and control characters".into()).into(),
        );
    }
    if let Ok(url) = url::Url::parse(source)
        && (url.password().is_some()
            || (matches!(url.scheme(), "http" | "https") && !url.username().is_empty()))
    {
        return Err(
            Error::Invalid("Keep credentials out of Target source locations".into()).into(),
        );
    }
    Ok(())
}

async fn create(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    key: Key,
    Input(body): Input<CreateTarget>,
) -> Result<Json<Target>> {
    if !me.admin {
        return Err(Error::Forbidden.into());
    }
    validate(
        &body.name,
        &body.description,
        &body.source,
        &body.source_revision,
    )?;
    let initial = Definition {
        agents: agents::defaults(),
        ..Default::default()
    };
    Ok(Json(
        server
            .store
            .create_target(me.id, &key.command(&body)?, &body, &initial)
            .await?,
    ))
}

async fn detail(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<TargetDetail>> {
    Ok(Json(server.store.scope(me.id, id).detail().await?))
}

async fn update(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(body): Input<UpdateTarget>,
) -> Result<Json<Target>> {
    validate(
        &body.name,
        &body.description,
        &body.source,
        &body.source_revision,
    )?;
    Ok(Json(
        server
            .store
            .scope(me.id, id)
            .update_target(&key.command(&body)?, &body)
            .await?,
    ))
}

async fn members(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Member>>> {
    Ok(Json(server.store.scope(me.id, id).members().await?))
}

async fn grant(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, principal)): Path<(Uuid, Uuid)>,
    key: Key,
    Input(body): Input<ChangeMembership>,
) -> Result<Json<Vec<Member>>> {
    let scope = server.store.scope(me.id, id);
    scope.authorize(Access::Owner).await?;
    if body.access.is_some() && !server.auth.principals().any(|actor| actor.id == principal) {
        return Err(
            Error::Invalid("Choose an active principal from this installation".into()).into(),
        );
    }
    let next = scope
        .change_membership(&key.command(&body)?, principal, body.access)
        .await?;
    server.dispatcher.spawn(scope);
    Ok(Json(next))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sources_are_metadata_without_credentials() {
        for bad in [
            "https://user:secret@example.com/path",
            "https://key@example.com",
            "foo\nbar",
        ] {
            assert!(validate("project", "", bad, "").is_err());
        }
        assert!(validate("project", "", "git@example.com:name/repo", "main").is_ok());
        assert!(validate("  ", "", "", "").is_err());
    }
}
