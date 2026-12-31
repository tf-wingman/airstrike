//! A run always starts from explicit case, variant and target IDs. A missing
//! selector never means "all". Schedules keep this selection across revisions.

use crate::{App, Error, Result, assets};
use airstrike_cases::Case;
use airstrike_executor::{Selection as Variant, Target};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    pub purpose: String,
    pub targets: Vec<String>,
    pub selected: Vec<Variant>,
}

impl Selection {
    /// Validate the request independently of the availability of a checkout.
    pub(crate) fn validate(&self) -> Result<()> {
        if !matches!(
            self.purpose.as_str(),
            "pr" | "merge" | "broader" | "release"
        ) {
            return Err(Error::bad("Select a run purpose."));
        }
        if self.targets.is_empty() || self.targets.iter().any(|id| id.trim().is_empty()) {
            return Err(Error::bad("Select at least one target."));
        }
        if self.selected.is_empty()
            || self
                .selected
                .iter()
                .any(|v| v.case_id.trim().is_empty() || v.variant_id.trim().is_empty())
        {
            return Err(Error::bad("Select at least one case and variant."));
        }
        if self.targets.iter().collect::<BTreeSet<_>>().len() != self.targets.len()
            || self.selected.iter().collect::<BTreeSet<_>>().len() != self.selected.len()
        {
            return Err(Error::bad(
                "Each target and case variant must appear only once.",
            ));
        }
        Ok(())
    }

    pub(super) fn authorize(
        &self,
        pool: &[Target],
        allowed: &[String],
        max_cases: usize,
    ) -> Result<Vec<Target>> {
        self.validate()?;
        if self
            .selected
            .iter()
            .map(|v| &v.case_id)
            .collect::<BTreeSet<_>>()
            .len()
            > max_cases
        {
            return Err(Error::bad(format!(
                "The selection exceeds the {max_cases} case limit."
            )));
        }
        self.authorized_targets(pool, allowed)
    }

    /// A saved run can still be reviewed after the dispatch budget changes.
    pub(super) fn authorized_targets(
        &self,
        pool: &[Target],
        allowed: &[String],
    ) -> Result<Vec<Target>> {
        self.targets
            .iter()
            .map(|id| {
                pool.iter()
                    .find(|target| target.id == *id && allowed.contains(id))
                    .cloned()
                    .ok_or_else(|| {
                        Error::forbidden("A selected target is not authorized for this product.")
                    })
            })
            .collect()
    }

    pub(super) fn check_variants(&self, cases: &[Case]) -> Result<()> {
        let known = cases
            .iter()
            .flat_map(|c| c.variants.iter().map(|v| (&c.id, &v.id)))
            .collect::<BTreeSet<_>>();
        if self
            .selected
            .iter()
            .any(|v| !known.contains(&(&v.case_id, &v.variant_id)))
        {
            return Err(Error::conflict(
                "A selected case or variant is missing. Reload the selection.",
            ));
        }
        Ok(())
    }
}

/// A user can only schedule variants that exist now. If one disappears before
/// a due start, the executor records the missing variant alongside other work.
pub(crate) async fn validate_selection(
    app: &App,
    project_id: Uuid,
    selection: &Selection,
) -> Result<()> {
    let project = app.project(project_id).await?;
    selection.authorize(
        &app.targets,
        &project.settings.targets,
        project.settings.budget.max_cases,
    )?;
    let mut tree = assets::tree(app, project_id, None).await?;
    tree.cases.append(&mut tree.journeys);
    selection.check_variants(&tree.cases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn selection() -> Selection {
        serde_json::from_value(json!({
            "purpose":"pr", "targets":["local"],
            "selected":[{"case_id":"read","variant_id":"guest"}, {"case_id":"read","variant_id":"user"}]
        })).unwrap()
    }

    #[test]
    fn only_explicit_distinct_work_can_start() {
        let mut item = selection();
        assert!(item.validate().is_ok());
        item.selected.push(item.selected[0].clone());
        assert!(item.validate().is_err());
        item.selected.clear();
        assert!(item.validate().is_err());
        let mut item = selection();
        item.targets.clear();
        assert!(item.validate().is_err());
        item.targets = vec!["local".into(); 2];
        assert!(item.validate().is_err());
        item.targets.pop();
        item.purpose = "other".into();
        assert!(item.validate().is_err());
    }

    #[test]
    fn count_families_once_and_never_grant_a_target_by_name_alone() {
        let mut item = selection();
        let pool = [Target::local("test build")];
        let allowed = vec!["local".into()];
        assert_eq!(item.authorize(&pool, &allowed, 1).unwrap(), pool);
        assert!(item.authorize(&pool, &[], 1).is_err());
        assert!(item.authorize(&[], &allowed, 1).is_err());
        item.selected[1].case_id = "write".into();
        assert!(item.authorize(&pool, &allowed, 1).is_err());
    }

    #[test]
    fn a_variant_belongs_to_one_named_case() {
        let cases = serde_json::from_value::<Vec<Case>>(json!([{
            "schema_version":1,"id":"read","revision":1,"suite_id":"documents","title":"Read",
            "variants":[{"id":"guest"},{"id":"user"}]
        }]))
        .unwrap();
        let mut item = selection();
        assert!(item.check_variants(&cases).is_ok());
        item.selected[1].case_id = "write".into();
        assert!(item.check_variants(&cases).is_err());
    }
}
