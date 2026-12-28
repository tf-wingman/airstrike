//! Build every accepted plan on the server using the locked Target revision.
//! A client may select work but cannot submit its own execution manifest.

use airstrike_core::{execution, planner, programs};
use airstrike_model::{Access, Binding, LaunchScope, Plan, Run, TargetDetail};
use airstrike_storage::{Error, Result};

/// Offline preview for a declaration without access to an installation.
pub fn preview(detail: &TargetDetail, scope: &LaunchScope) -> Result<Plan> {
    programs::validate_programs(&detail.definition).map_err(Error::Invalid)?;
    planner::compile(detail, scope).map_err(Error::Invalid)
}

pub fn preview_with_bindings(
    detail: &TargetDetail,
    scope: &LaunchScope,
    bindings: &[Binding],
) -> Result<Plan> {
    programs::validate_programs(&detail.definition).map_err(Error::Invalid)?;
    planner::compile_with_bindings(detail, scope, bindings).map_err(Error::Invalid)
}

/// Offline fixture helper. Production launches always supply actual grants.
pub fn prepare_run(
    detail: &TargetDetail,
    scope: &LaunchScope,
    digest: Option<&str>,
    actor: &str,
) -> Result<Run> {
    accept(detail, digest, actor, || preview(detail, scope))
}

/// Human launches supply the preview digest. A Coordinator can accept the
/// current revision in one operation. Both paths still recheck it on insert.
pub fn prepare_run_with_bindings(
    detail: &TargetDetail,
    scope: &LaunchScope,
    digest: Option<&str>,
    actor: &str,
    bindings: &[Binding],
) -> Result<Run> {
    accept(detail, digest, actor, || {
        preview_with_bindings(detail, scope, bindings)
    })
}

fn accept(
    detail: &TargetDetail,
    digest: Option<&str>,
    actor: &str,
    compile: impl FnOnce() -> Result<Plan>,
) -> Result<Run> {
    if detail.target.access < Access::Operator {
        return Err(Error::Forbidden);
    }
    if detail.target.archived {
        return Err(Error::Conflict(
            "Restore the Target before launching work".into(),
        ));
    }
    let plan = compile()?;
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
    fn stale_host_capabilities_invalidate_an_otherwise_current_preview() {
        let detail = TargetDetail {
            target: Target {
                id: Uuid::now_v7(),
                revision: 1,
                access: Access::Owner,
                ..Default::default()
            },
            definition: serde_json::from_str(include_str!(
                "../../../examples/document-checks.json"
            ))
            .unwrap(),
        };
        let scope = LaunchScope::default();
        let grants = [Binding {
            key: "local".into(),
            enabled: true,
            ..Default::default()
        }];
        let preview = preview_with_bindings(&detail, &scope, &grants).unwrap();
        let launch = |bindings: &[Binding]| {
            prepare_run_with_bindings(&detail, &scope, Some(&preview.digest), "Tester", bindings)
        };
        assert_eq!(launch(&grants).unwrap().plan, preview);
        assert!(matches!(launch(&[]), Err(Error::Conflict(_))));
    }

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
