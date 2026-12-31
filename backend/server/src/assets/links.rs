//! An explicit user review connects the current plan to exact variants and
//! checks. It changes only the design index. It never accepts a case or runs it.

use airstrike_cases::{Case, Mode};
use airstrike_design::{DESIGN_PATH, Design, Link};
use airstrike_planner::{Obligation, Plan, SCOPE_PATH};
use airstrike_repo::Repo;
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

use super::{App, JOURNEY, Stale, Tree, at, design, edit, with_repo};

struct Scope {
    plan: Plan,
    index: Design,
}

impl Scope {
    fn load(repo: &Repo, revision: &str, files: &[String]) -> Result<Self> {
        let bytes = repo
            .read(revision, SCOPE_PATH)
            .context("Select a scope plan before linking checks.")?;
        let plan: Plan = serde_json::from_slice(&bytes).context("Invalid scope plan.")?;
        let index = if files.iter().any(|path| path == DESIGN_PATH) {
            serde_json::from_slice(&repo.read(revision, DESIGN_PATH)?)
                .context("Invalid design index. Repair it before linking checks.")?
        } else {
            Design::new(plan.source_revision.clone())
        };
        Ok(Self { plan, index })
    }

    fn for_case(repo: &Repo, revision: &str, case_id: &str) -> Result<(Self, Case)> {
        ensure!(
            !case_id.starts_with(JOURNEY),
            "Only a case can link to an obligation."
        );
        let case = edit::read_case(repo, revision, case_id)?;
        case.validate(Mode::Draft)?;
        let files = repo.list(revision, "inventories")?;
        Ok((Self::load(repo, revision, &files)?, case))
    }

    fn review(self, repo: &Repo, revision: String, case: Case) -> Review {
        let status = design::fingerprint(repo, &revision, &case)
            .and_then(|_| self.index.verified_links(&case, &self.plan));
        let selected = self
            .plan
            .obligations
            .into_iter()
            .filter(|o| {
                case.obligation_ids.contains(&o.id)
                    && o.selected
                    && o.decision == "include"
                    && self.plan.selected.contains(&o.id)
            })
            .collect();
        Review {
            revision,
            selected,
            case_revision: case.revision,
            verified: status.is_ok(),
            reason: status.err().map_or_else(String::new, |e| format!("{e:#}")),
            links: self.index.suggested_links(&case.id).to_vec(),
            case_id: case.id,
        }
    }
}

/// Passing a case to a plan through its list of IDs alone would grant stale
/// coverage. Use the same verified mapping as the release report.
pub(super) fn annotate(repo: &Repo, tree: &mut Tree) {
    if !tree.files.iter().any(|p| p == SCOPE_PATH) {
        return;
    }
    let scope = Scope::load(repo, &tree.revision, &tree.files);
    let mut owners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for case in &tree.cases {
        let verified = scope
            .as_ref()
            .map_err(|e| format!("{e:#}"))
            .and_then(|scope| {
                if let Some(issue) = tree.diagnostics[&case.id]
                    .iter()
                    .find(|d| d.path == "references")
                {
                    return Err(issue.message.clone());
                }
                scope
                    .index
                    .verified_links(case, &scope.plan)
                    .map_err(|e| format!("{e:#}"))
            });
        match verified {
            Ok(links) => {
                for link in links {
                    owners
                        .entry(&link.obligation_id)
                        .or_default()
                        .push(&case.id);
                }
            }
            Err(error) => {
                tree.link_issues.insert(case.id.clone(), error);
            }
        }
    }
    // A locally valid link can still be ambiguous across the full plan.
    // Keep independently verified obligations on the same case visible.
    for (id, cases) in owners {
        if let [owner] = cases.as_slice() {
            tree.verified_obligations
                .entry((*owner).to_owned())
                .or_default()
                .push(id.to_owned());
        } else {
            let message = format!(
                "Obligation {id} has multiple cases ({}). Keep one link.",
                cases.join(", ")
            );
            for owner in cases {
                tree.link_issues
                    .entry(owner.to_owned())
                    .and_modify(|prior| {
                        prior.push(' ');
                        prior.push_str(&message);
                    })
                    .or_insert_with(|| message.clone());
            }
        }
    }
}

#[derive(Serialize, Debug)]
pub(super) struct Review {
    revision: String,
    case_id: String,
    case_revision: u32,
    selected: Vec<Obligation>,
    verified: bool,
    links: Vec<Link>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    revision: Option<String>,
    case_id: String,
}

pub(super) async fn show(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Query(query): Query<Selection>,
) -> crate::Result<Json<Review>> {
    with_repo(&app, id, move |repo| {
        let sha = at(repo, query.revision)?;
        let (scope, case) = Scope::for_case(repo, &sha, &query.case_id)?;
        Ok(scope.review(repo, sha, case))
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Confirmation {
    base: String,
    case_id: String,
    revision: u32,
    links: Vec<Link>,
    #[serde(default)]
    reason: String,
}

impl Confirmation {
    fn save(self, repo: &Repo, user: &str) -> Result<Review> {
        edit::public_text(&self.reason)?;
        let (mut scope, case) = Scope::for_case(repo, &self.base, &self.case_id)?;
        if case.revision != self.revision {
            bail!(Stale);
        }
        design::fingerprint(repo, &self.base, &case)?;
        scope.index.confirm_links(&case, &scope.plan, self.links)?;
        let reason = if self.reason.trim().is_empty() {
            format!(
                "Confirm obligation links for {} revision {}",
                case.id, case.revision
            )
        } else {
            self.reason
        };
        let protected: Vec<_> = design::paths(&case)
            .chain([SCOPE_PATH.to_owned()])
            .collect();
        let revision = repo.commit_if(
            &self.base,
            user,
            &reason,
            &[edit::document(DESIGN_PATH, &scope.index)?],
            &protected,
        )?;
        Ok(scope.review(repo, revision, case))
    }
}

pub(super) async fn confirm(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(input): Json<Confirmation>,
) -> crate::Result<Json<Review>> {
    let user = app.user.clone();
    with_repo(&app, id, move |repo| input.save(repo, &user))
        .await
        .map(Json)
}

#[cfg(test)]
mod tests;
