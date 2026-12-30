//! The preview, the deployed test and its prior revisions have separate identities.
use super::{
    Result,
    input::{Input, Key},
};
use crate::{preview_with_bindings, service::Service, validate_edit};
use airstrike_model::*;
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/definition", put(save))
        .route("/targets/{target}/matrix/page", post(matrix_page))
        .route("/targets/{target}/matrix/cases", post(product_cases))
        .route("/targets/{target}/matrix/preview", post(preview_matrix))
        .route("/targets/{target}/matrix/generate", post(preview_product))
        .route("/targets/{target}/matrix/cells", post(save_cells))
        .route("/targets/{target}/revisions", get(history))
        .route("/targets/{target}/revisions/{number}", get(revision))
        .route("/targets/{target}/preview", post(plan))
}

// Preview the exact replacement for one saved table. A separate, revision-
// guarded definition save commits it only after the operator reviews it.
async fn preview_product(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Input(query): Input<MatrixProductRequest>,
) -> Result<Json<MatrixProductPreview>> {
    let current = server.store.scope(me.id, id).detail().await?;
    if current.target.access == Access::Viewer {
        return Err(Error::Forbidden.into());
    }
    if current.target.revision != query.revision {
        return Err(Error::Conflict("Target changed. Reload before previewing.".into()).into());
    }
    let preview = server
        .compute(move || {
            let mut definition = current.definition;
            let i = definition
                .matrices
                .iter()
                .position(|m| m.key == query.matrix)
                .ok_or_else(|| Error::Invalid("Unknown Spec Matrix".into()))?;
            if definition.matrices[i].product.is_some() {
                return Err(Error::Invalid(
                    "This matrix already uses all combinations.".into(),
                ));
            }
            let added = generate_product(&mut definition, &query.matrix, query.default.into())
                .map_err(Error::Invalid)?;
            airstrike_core::validation::validate(&definition).map_err(Error::Invalid)?;
            let matrix = &definition.matrices[i];
            let totals = matrix.totals(&definition).map_err(Error::Invalid)?;
            if !totals.fits_json_numbers(matrix.columns.len()) {
                return Err(Error::Invalid(
                    "Narrow the matrix to preview exact coverage.".into(),
                ));
            }
            Ok(MatrixProductPreview {
                revision: query.revision,
                matrix: definition.matrices.swap_remove(i),
                totals,
                added: added as u64,
            })
        })
        .await?;
    Ok(Json(preview))
}

// A draft can introduce shared parameters, operations and assertions together.
// Check them as a unit and read a page without writing a revision or running a plan.
async fn preview_matrix(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Input(MatrixDraftPage { definition, query }): Input<MatrixDraftPage>,
) -> Result<Json<MatrixPage>> {
    let current = server.store.scope(me.id, id).detail().await?;
    if current.target.access == Access::Viewer {
        return Err(Error::Forbidden.into());
    }
    if current.target.revision != query.revision {
        return Err(Error::Conflict("Target changed. Reload before previewing.".into()).into());
    }
    let page = server
        .compute(move || {
            validate_edit(current.target.access, &current.definition, &definition)?;
            query.read(&definition).map_err(Error::Invalid)
        })
        .await?;
    Ok(Json(page))
}

async fn matrix_page(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Input(query): Input<MatrixPageRequest>,
) -> Result<Json<MatrixPage>> {
    let def = server
        .store
        .scope(me.id, id)
        .definition(query.revision)
        .await?;
    let page = server
        .compute(move || query.read(&def).map_err(Error::Invalid))
        .await?;
    Ok(Json(page))
}

async fn product_cases(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Input(query): Input<ProductCaseQuery>,
) -> Result<Json<ProductCasePage>> {
    let def = server
        .store
        .scope(me.id, id)
        .definition(query.revision)
        .await?;
    let page = server
        .compute(move || query.read(&def).map_err(Error::Invalid))
        .await?;
    Ok(Json(page))
}

async fn history(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Revision>>> {
    Ok(Json(server.store.scope(me.id, id).revisions().await?))
}
async fn revision(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, number)): Path<(Uuid, i32)>,
) -> Result<Json<Definition>> {
    Ok(Json(
        server.store.scope(me.id, id).definition(number).await?,
    ))
}

async fn save(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(body): Input<SaveDefinition>,
) -> Result<Json<TargetDetail>> {
    let cmd = key.command(&body)?;
    persist(&server, &me, id, cmd, body.revision, body.reason, |_| {
        Ok(body.definition)
    })
    .await
}

async fn save_cells(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(body): Input<SaveMatrixCells>,
) -> Result<Json<TargetDetail>> {
    let cmd = key.command(&body)?;
    persist(
        &server,
        &me,
        id,
        cmd,
        body.revision,
        body.reason,
        move |current| {
            airstrike_core::matrix::edit_cells(current, &body.edits).map_err(Error::Invalid)
        },
    )
    .await
}

async fn persist(
    server: &Service,
    me: &Me,
    id: Uuid,
    cmd: airstrike_storage::Command,
    revision: i32,
    reason: String,
    update: impl FnOnce(&Definition) -> airstrike_storage::Result<Definition> + Send + 'static,
) -> Result<Json<TargetDetail>> {
    let scope = server.store.scope(me.id, id);
    if let Some(prior) = scope.lookup(&cmd).await? {
        return Ok(Json(prior));
    }
    if reason.trim().is_empty() || reason.len() > 4096 || reason.contains('\0') {
        return Err(
            Error::Invalid("Provide a reason for the revision, up to 4096 bytes".into()).into(),
        );
    }
    let current = scope.detail().await?;
    if current.target.access == Access::Viewer {
        return Err(Error::Forbidden.into());
    }
    if current.target.revision != revision {
        return Err(Error::Conflict("Target changed. Reload before saving.".into()).into());
    }
    let registry = server.registry.clone();
    let body = server
        .compute(move || {
            let mut definition = update(&current.definition)?;
            mark_corrections(&current.definition, &mut definition);
            validate_edit(current.target.access, &current.definition, &definition)?;
            if definition.hosts != current.definition.hosts {
                registry.check(id, &definition)?;
            }
            Ok(SaveDefinition {
                revision,
                reason,
                definition,
            })
        })
        .await?;
    Ok(Json(scope.save_definition(&cmd, &body).await?))
}

// Direct edits take precedence over inference and invalidate a prior
// endorsement. Preserve unchanged items and explicit reclassifications when
// a client sends the whole definition back.
fn mark_corrections(current: &Definition, proposed: &mut Definition) {
    fn correct<T: Into<Option<Origin>> + From<Origin> + Copy>(origin: &mut T) {
        if matches!((*origin).into(), Some(Origin::Inferred | Origin::Approved)) {
            *origin = Origin::Manual.into();
        }
    }
    macro_rules! protect {
        ($collection:ident) => {{
            let prior: std::collections::HashMap<_, _> = current
                .$collection
                .iter()
                .map(|item| (item.key.as_str(), item))
                .collect();
            for item in &mut proposed.$collection {
                if let Some(old) = prior.get(item.key.as_str())
                    && old.origin == item.origin
                    && *old != item
                {
                    correct(&mut item.origin);
                }
            }
        }};
    }
    protect!(hosts);
    protect!(resources);
    protect!(dimensions);
    protect!(matrices);
    protect!(campaigns);
    protect!(programs);
    protect!(actions);
    protect!(behaviors);
    protect!(cases);
}

async fn plan(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Input(input): Input<LaunchScope>,
) -> Result<Json<Plan>> {
    let current = server.store.scope(me.id, id).detail().await?;
    let bindings = server.registry.visible(id);
    Ok(Json(
        server
            .compute(move || preview_with_bindings(&current, &input, &bindings))
            .await?,
    ))
}

#[test]
fn direct_cell_edits_protect_only_the_changed_matrix() {
    let mut prior = Definition::default();
    for (key, origin) in [("editing", Origin::Inferred), ("export", Origin::Approved)] {
        prior.matrices.push(SpecMatrix {
            key: key.into(),
            origin: Some(origin),
            columns: vec!["action:save".into()],
            variants: vec![MatrixVariant::default()],
            ..Default::default()
        });
    }
    for (index, intent) in [(0, CellIntent::Off), (1, CellIntent::Required)] {
        let mut next = prior.clone();
        next.matrices[index].variants[0]
            .cells
            .insert("action:save".into(), intent);
        mark_corrections(&prior, &mut next);
        assert_eq!(next.matrices[index].origin, Some(Origin::Manual));
        assert_eq!(next.matrices[1 - index], prior.matrices[1 - index]);
    }
}
