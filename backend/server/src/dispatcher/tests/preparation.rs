//! The two worker profiles have independent command grants and journals.
//! Only the registered handoff bytes can cross the private workspaces.

use super::*;
use airstrike_model::{Artifact, Verdict};
use airstrike_workers::CommandSpec;

fn command(script: &str, inputs: &[&str], publish: bool) -> CommandSpec {
    CommandSpec {
        executable: "/bin/sh".into(),
        args: vec!["-ec".into(), script.into()],
        trusted: true,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        publish,
        ..Default::default()
    }
}

async fn project() -> anyhow::Result<Option<Fixture>> {
    let build = command("printf compiled > output.bin", &[], true);
    let stage = command(
        r#"test "$(cat build.bin)" = compiled
           printf prepared > output.bin"#,
        &["build.bin"],
        true,
    );
    let check = command(
        r#"test "$(cat fixture.bin)" = prepared
           test "$(cat build.bin)" = compiled
           test ! -e output.bin
           printf ready"#,
        &["fixture.bin", "build.bin"],
        false,
    );
    let builder = WorkerProfile {
        commands: [("compile".into(), build)].into(),
        ..Default::default()
    };
    let tester = WorkerProfile {
        commands: [("prepare".into(), stage), ("verify".into(), check)].into(),
        ..Default::default()
    };
    let definition = json!({
        "hosts": [
            {"key":"build", "binding":"builder", "build":true},
            {"key":"test", "binding":"tester", "test":true}
        ],
        "actions":[{"key":"verify"}],
        "behaviors":[{"key":"ready", "action":"verify",
            "check":{"field":"stdout", "value":"ready"}}],
        "cases":[{"key":"smoke", "build":"compile", "fixture":"prepare", "steps":[
            {"key":"check", "action":"verify", "behaviors":["ready"],
             "task":{"kind":"command", "command":"verify"}}
        ]}]
    });
    launch_profiles(definition, [("builder", builder), ("tester", tester)]).await
}

async fn compile(
    f: &Fixture,
    scope: &Scope,
    jobs: &mut roster::Roster,
) -> anyhow::Result<Artifact> {
    let runtime = &f.dispatcher.runtime;
    let (build, plan) = jobs.admit(scope).await?.expect("eligible build");
    assert_eq!(build.host, "build");
    assert_eq!(build.step.key, "_build");
    assert!(build.attachments.is_empty());
    let obs = runtime
        .perform(scope, &plan, &build, CancellationToken::new())
        .await?;
    assert_eq!(obs.state, ObservationState::Completed, "{obs:?}");
    let file = obs.files[0].clone();
    assert_eq!(file.name, "build.bin");
    jobs.record(runtime, scope, &build, obs).await?;
    Ok(file)
}

#[tokio::test]
async fn build_and_fixture_cross_worker_boundaries_and_survive_takeover() -> anyhow::Result<()> {
    let Some(f) = project().await? else {
        return Ok(());
    };
    let runtime = &f.dispatcher.runtime;
    let old = f.lease().await?;
    let mut jobs = roster::Roster::restore(&old, runtime).await?;
    let build = compile(&f, &old, &mut jobs).await?;
    let (fixture, plan) = jobs.admit(&old).await?.unwrap();
    assert_eq!(fixture.host, "test");
    assert_eq!(fixture.step.key, "_fixture");
    assert_eq!(fixture.attachments, std::slice::from_ref(&build));
    let receipt = runtime
        .perform(&old, &plan, &fixture, CancellationToken::new())
        .await?;
    assert_eq!(receipt.state, ObservationState::Completed, "{receipt:?}");
    let prepared = receipt.files[0].clone();
    assert_eq!(prepared.name, "fixture.bin");
    // Simulate losing the scheduler after staging, before recording the result.
    old.release_lease().await?;
    let next = f.lease().await?;
    let mut restored = roster::Roster::restore(&next, runtime).await?;
    let (check, plan) = restored.admit(&next).await?.unwrap();
    assert_eq!(check.step.key, "check");
    assert_eq!(check.attempt_id, fixture.attempt_id);
    assert_eq!(check.attachments, [build, prepared]);
    let request = Request::prepare(&plan, &check, &runtime.workers, &runtime.grants)
        .map_err(anyhow::Error::msg)?;
    let inputs = request
        .inputs(&next, &runtime.artifacts)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(inputs[0].data, b"prepared");
    assert_eq!(inputs[1].data, b"compiled");
    let obs = runtime
        .perform(&next, &plan, &check, CancellationToken::new())
        .await?;
    assert_eq!(obs.stdout, "ready", "{obs:?}");
    restored.record(runtime, &next, &check, obs).await?;
    let run = next.run(f.run.id).await?;
    assert_eq!(run.assessment.verdict, Verdict::Pass);
    assert_eq!(run.jobs[0].trials[0].attempts[0].observations.len(), 3);
    assert!(next.incidents().await?.is_empty());
    next.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn missing_input_blocks_before_delivery_and_quarantines_unverified_replay()
-> anyhow::Result<()> {
    for dispatched in [false, true] {
        let Some(f) = project().await? else {
            return Ok(());
        };
        let runtime = &f.dispatcher.runtime;
        let scope = f.lease().await?;
        let mut jobs = roster::Roster::restore(&scope, runtime).await?;
        let build = compile(&f, &scope, &mut jobs).await?;
        let (fixture, plan) = jobs.admit(&scope).await?.unwrap();
        let request = Request::prepare(&plan, &fixture, &runtime.workers, &runtime.grants)
            .map_err(anyhow::Error::msg)?;
        let original = request
            .inputs(&scope, &runtime.artifacts)
            .await
            .map_err(anyhow::Error::msg)?;
        let perform = || runtime.perform(&scope, &plan, &fixture, CancellationToken::new());
        if dispatched {
            assert_eq!(perform().await?.state, ObservationState::Completed);
        }
        // Keep the database reference but simulate loss of the immutable bytes.
        let (key, _) = scope.artifact(f.run.id, build.id).await?;
        std::fs::remove_file(f._root.path().join("objects").join(key))?;
        if dispatched {
            // A receipt exists, yet lookup cannot prove the original payload.
            assert!(request.lookup(original).await.is_some());
            scope.release_lease().await?;
            let next = f.lease().await?;
            let mut recovered = roster::Roster::restore(&next, runtime).await?;
            assert!(recovered.admit(&next).await?.is_none());
            let run = next.run(f.run.id).await?;
            assert!(run.jobs[0].quarantined);
            assert_eq!(
                run.jobs[0].trials[0].attempts[0].observations[1].state,
                ObservationState::Uncertain
            );
            next.release_lease().await?;
        } else {
            let blocked = perform().await?;
            assert_eq!(blocked.state, ObservationState::Blocked);
            assert!(request.lookup(original).await.is_none());
            jobs.record(runtime, &scope, &fixture, blocked).await?;
            let run = scope.run(f.run.id).await?;
            assert_eq!(run.status, State::Blocked);
            assert!(!run.jobs[0].quarantined);
            scope.release_lease().await?;
        }
        assert_eq!(f.scope.incidents().await?.len(), 1);
    }
    Ok(())
}
