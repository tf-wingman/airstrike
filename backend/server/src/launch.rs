//! Build every accepted plan on the server using the locked Target revision.
//! A client may select work but cannot submit its own execution manifest.

use airstrike_core::{execution, planner, programs};
use airstrike_model::{Access, LaunchScope, Plan, Run, TargetDetail};
use airstrike_storage::{Error, Result};

pub fn preview(detail: &TargetDetail, scope: &LaunchScope) -> Result<Plan> {
    programs::validate_programs(&detail.definition).map_err(Error::Invalid)?;
    planner::compile(detail, scope).map_err(Error::Invalid)
}

/// Human launches supply the preview digest. A Coordinator can accept the
/// current revision in one operation. Both paths still recheck it on insert.
pub fn prepare_run(
    detail: &TargetDetail,
    scope: &LaunchScope,
    digest: Option<&str>,
    actor: &str,
) -> Result<Run> {
    if detail.target.access < Access::Operator {
        return Err(Error::Forbidden);
    }
    if detail.target.archived {
        return Err(Error::Conflict(
            "Restore the Target before launching work".into(),
        ));
    }
    let plan = preview(detail, scope)?;
    if digest.is_some_and(|value| value != plan.digest) {
        return Err(Error::Conflict(
            "The plan changed. Preview the current revision before starting.".into(),
        ));
    }
    execution::create(plan, actor).map_err(Error::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Target;
    use uuid::Uuid;

    #[test]
    fn changing_campaign_or_revision_cannot_reuse_a_preview() {
        let mut detail = TargetDetail {
            target: Target {
                id: Uuid::now_v7(),
                revision: 1,
                access: Access::Operator,
                ..Default::default()
            },
            definition: serde_json::from_str(include_str!(
                "../../../examples/document-checks.json"
            ))
            .unwrap(),
        };
        let scope = LaunchScope::default();
        let plan = preview(&detail, &scope).unwrap();
        let start = |detail: &TargetDetail, scope: &LaunchScope| {
            prepare_run(detail, scope, Some(&plan.digest), "Tester")
        };
        let run = start(&detail, &scope).unwrap();
        assert_eq!(run.plan, plan);
        assert_eq!(run.jobs.len(), 2);
        let other = LaunchScope {
            campaign: "viewer".into(),
            ..Default::default()
        };
        assert!(matches!(start(&detail, &other), Err(Error::Conflict(_))));
        detail.target.revision += 1;
        assert!(matches!(start(&detail, &scope), Err(Error::Conflict(_))));
        assert_eq!(
            prepare_run(&detail, &other, None, "Coordinator")
                .unwrap()
                .jobs
                .len(),
            1
        );
        detail.target.access = Access::Viewer;
        assert!(matches!(
            prepare_run(&detail, &scope, None, "Reader"),
            Err(Error::Forbidden)
        ));
    }
}
