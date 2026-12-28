use super::*;
use airstrike_model::{
    CommandKind, Control, Host, Observation, ObservationState, Program, ProgramKind, Resource, Run,
    State,
};

fn complete(run: &mut Run, group: &[Work]) {
    let receipts = group
        .iter()
        .map(|work| {
            let observation = Observation {
                step: work.step.key.clone(),
                exit_code: Some(0),
                ..Default::default()
            };
            (work, observation)
        })
        .collect();
    record_many(run, receipts).unwrap();
}

fn keys(work: &[Work]) -> Vec<&str> {
    work.iter().map(|w| w.assignment_key.as_str()).collect()
}

#[test]
fn retry_only_the_eligible_failure_without_repeating_siblings_or_resampling() {
    let mut run = example(&["probe"], 3, 1);
    run.plan.definition.hosts[0].parallelism = 3;
    run.plan.definition.programs.push(Program {
        key: "transient".into(),
        kind: ProgramKind::Recovery,
        content: r#"{"cases":["example"],"max_retries":1}"#.into(),
        active: true,
        ..Default::default()
    });
    let first = admit_many(&mut run, &[], 3).unwrap();
    let failed = Observation {
        step: "probe".into(),
        state: ObservationState::Error,
        ..Default::default()
    };
    let answered = Observation {
        stdout: "reply".into(),
        ..failed.clone()
    };
    let success = Observation {
        step: "probe".into(),
        exit_code: Some(0),
        ..Default::default()
    };
    record_many(
        &mut run,
        vec![
            (&first[2], success),
            (&first[1], answered),
            (&first[0], failed),
        ],
    )
    .unwrap();
    assert_eq!(run.jobs[1].status, State::Error);
    assert_eq!(run.jobs[2].status, State::Finished);
    let retry = admit_many(&mut run, &[], 3).unwrap();
    assert_eq!(keys(&retry), ["job0"]);
    assert_eq!(retry[0].trial_id, first[0].trial_id);
    assert_ne!(retry[0].attempt_id, first[0].attempt_id);
    complete(&mut run, &retry);
    assert_eq!(run.status, State::Error);
    assert_eq!(run.jobs[0].trials[0].attempts.len(), 2);
    assert!(
        run.jobs[1..]
            .iter()
            .all(|job| job.trials[0].attempts.len() == 1)
    );
}

#[test]
fn stable_scan_matches_individual_admissions_and_waits_for_verified_dependencies() {
    let mut run = example(&["check"], 6, 1);
    run.plan.definition.hosts[0].parallelism = 3;
    run.plan.assignments[0].blocked = "Unavailable".into();
    run.plan.assignments[1].requires.push("job0".into());
    run.plan.assignments[3].requires.push("job2".into());
    let mut single = run.clone();
    assert!(admit_many(&mut run, &[], 0).unwrap().is_empty());
    assert_eq!(run, single);

    let mut group = admit_many(&mut run, &[], 2).unwrap();
    assert_eq!(keys(&group), ["job2", "job4"]);
    for item in &group {
        let one = admit(&mut single, &[]).unwrap().unwrap();
        assert_eq!(one.job_id, item.job_id);
        assert_eq!(one.trial_id, item.trial_id);
        assert_eq!(one.host, item.host);
        assert_eq!(one.step, item.step);
    }
    assert_eq!(run.jobs[0].status, State::Blocked);
    assert_eq!(run.jobs[1].status, State::Blocked);
    assert_eq!(run.jobs[3].status, State::Queued);
    assert_eq!(run.revision, single.revision);

    group.extend(admit_many(&mut run, &[], usize::MAX).unwrap());
    assert_eq!(keys(&group), ["job2", "job4", "job5"]);
    assert_eq!(pending(&run).unwrap(), group);
    assert!(admit_many(&mut run, &[], 3).unwrap().is_empty());
    complete(&mut run, &group);
    let next = admit_many(&mut run, &[], 3).unwrap();
    assert_eq!(keys(&next), ["job3"]);
    complete(&mut run, &next);
    assert_eq!(run.status, State::Blocked);
}

#[test]
fn charge_new_and_resumed_claims_once_across_runs_and_hosts() {
    let mut run = example(&["open", "close"], 4, 1);
    let def = &mut run.plan.definition;
    def.hosts[0].parallelism = 4;
    def.hosts[0].capacity.insert("ram".into(), 1);
    for key in ["second", "third"] {
        def.hosts.push(Host {
            key: key.into(),
            binding: key.into(),
            ..def.hosts[0].clone()
        });
    }
    def.resources.push(Resource {
        key: "device".into(),
        capacity: 2,
        ..Default::default()
    });
    def.cases[0].claims = [("ram".into(), 1), ("device".into(), 1)].into();
    for assignment in &mut run.plan.assignments {
        assignment.hosts.extend(["second".into(), "third".into()]);
    }
    let mut other = run.clone();
    other.id = uuid::Uuid::now_v7();
    let first = admit_many(&mut other, &[], 1).unwrap();
    assert_eq!(first[0].host, "test");
    let open = admit_many(&mut run, &[other], 4).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].host, "second");
    complete(&mut run, &open);
    let resumed = admit_many(&mut run, &[], 4).unwrap();
    assert_eq!(keys(&resumed), ["job0", "job1"]);
    assert_eq!(resumed[0].attempt_id, open[0].attempt_id);
    assert_eq!(resumed[0].host, "second");
    assert_eq!(resumed[1].host, "test");
    assert!(admit_many(&mut run, &[], 4).unwrap().is_empty());
}

#[test]
fn continuation_keeps_its_exclusive_claim_until_permanently_blocked() {
    let mut run = example(&["open", "close"], 2, 1);
    let def = &mut run.plan.definition;
    def.hosts[0].parallelism = 2;
    let mut shared = def.cases[0].clone();
    shared.key = "shared".into();
    def.cases.push(shared);
    def.cases[0].exclusive = true;
    run.plan.assignments[1].case = "shared".into();
    let first = admit_many(&mut run, &[], 2).unwrap();
    assert_eq!(keys(&first), ["job0"]);
    complete(&mut run, &first);
    let mut resumed = run.clone();
    let next = admit_many(&mut resumed, &[], 2).unwrap();
    assert_eq!(keys(&next), ["job0"]);
    assert_eq!(next[0].attempt_id, first[0].attempt_id);

    // A newly visible holder prevents an exclusive continuation. The waiting
    // job must retain its claim against the second, nonexclusive candidate.
    let mut other = example(&["check"], 1, 1);
    other.target_id = run.target_id;
    admit(&mut other, &[]).unwrap().unwrap();
    assert!(admit_many(&mut run, &[other], 2).unwrap().is_empty());
    assert_eq!(run.jobs[0].status, State::Queued);

    // The same operation is unresolved on another host. Blocking the
    // continuation releases this host for the next independent assignment.
    let mut lost = example(&["check"], 1, 1);
    lost.target_id = run.target_id;
    lost.plan.definition.hosts[0].key = "remote".into();
    lost.plan.assignments[0].hosts = vec!["remote".into()];
    admit(&mut lost, &[]).unwrap().unwrap();
    recover(&mut lost).unwrap();
    let mut waiting_first = run.clone();
    waiting_first.jobs.reverse();
    let released = admit_many(&mut waiting_first, std::slice::from_ref(&lost), 2).unwrap();
    assert_eq!(keys(&released), ["job1"]);
    assert_eq!(keys(&admit_many(&mut run, &[lost], 2).unwrap()), ["job1"]);
    assert_eq!(run.jobs[0].status, State::Blocked);
}

#[test]
fn stopped_exclusive_build_holds_both_roles_until_abort() {
    let mut run = example(&["test"], 3, 1);
    let def = &mut run.plan.definition;
    def.hosts[0].parallelism = 4;
    def.hosts.push(Host {
        key: "builder".into(),
        binding: "builder".into(),
        build: true,
        parallelism: 4,
        ..Default::default()
    });
    def.cases[0].build = "compile".into();
    def.cases[0].exclusive = true;
    for assignment in &mut run.plan.assignments {
        assignment.build_hosts.push("builder".into());
    }
    let first = admit_many(&mut run, &[], 3).unwrap();
    assert_eq!(keys(&first), ["job0"]);
    assert_eq!(first[0].host, "builder");
    let mut request = Control {
        job_id: Some(first[0].job_id),
        command: CommandKind::Stop,
        revision: run.revision,
    };
    control(&mut run, &request, "operator").unwrap();
    complete(&mut run, &first);
    assert_eq!(run.jobs[0].status, State::Stopped);
    assert!(admit_many(&mut run, &[], 3).unwrap().is_empty());
    request.command = CommandKind::Abort;
    control(&mut run, &request, "operator").unwrap();
    assert_eq!(keys(&admit_many(&mut run, &[], 3).unwrap()), ["job1"]);
}
