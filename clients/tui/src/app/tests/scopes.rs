use super::*;
use airstrike_model::{ConfigurationRange, ConfigurationSlice, LaunchScope};

const FINAL_ROWS: &str = "Slice 3/3 · rows 129–141 of 141";

fn sliced() -> LaunchScope {
    LaunchScope {
        host: "primary".into(),
        campaign: "smoke".into(),
        slice: Some(ConfigurationSlice {
            number: 3,
            rows: 64,
        }),
        ..Default::default()
    }
}

fn plan(app: &App, scope: LaunchScope) -> Plan {
    Plan {
        target_id: app.work.queue.target().unwrap(),
        revision: 7,
        assignments: vec![Assignment::default()],
        digest: "accepted-digest".into(),
        configuration_range: scope.slice.as_ref().map(|_| ConfigurationRange {
            first: 129,
            last: 141,
            total: 141,
            slices: 3,
        }),
        scope,
        ..Default::default()
    }
}

#[test]
fn a_pending_or_rejected_preview_never_exposes_the_previous_launch() {
    let mut app = ready(Access::Operator);
    let full = plan(&app, LaunchScope::default());
    app.work.store.preview = Some(Box::new(full.clone()));
    app.work.preview(sliced()).unwrap();
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(app.work.preview(LaunchScope::default()).is_err());
    assert!(app.work.store.launchable().is_none());
    press(&mut app, 's');
    assert!(app.overlay.is_none());
    response(&mut app, request, Reply::Plan(Box::new(full)));
    assert!(app.work.store.launchable().is_none());
    assert!(app.work.notice.1.contains("different scope"));
    press(&mut app, 'p');
    let retry = app.work.queue.outgoing.pop_back().unwrap();
    assert!(matches!(&retry.operation, Operation::Read(Fetch::Plan(scope)) if *scope == sliced()));
    let accepted = plan(&app, sliced());
    response(&mut app, retry, Reply::Plan(Box::new(accepted.clone())));
    assert_eq!(app.work.store.launchable(), Some(&accepted));
    press(&mut app, 's');
    assert!(app.overlay.is_some());
    app.work.store.detail.as_mut().unwrap().target.revision += 1;
    press(&mut app, 'y');
    assert!(!app.work.queue.busy());
}

#[test]
fn normalized_filters_and_a_short_final_slice_match_but_shifted_or_missing_rows_do_not() {
    let app = ready(Access::Operator);
    let mut request = sliced();
    request.cases = vec!["write".into(), "read".into()];
    request
        .when
        .insert("region".into(), vec!["west".into(), "east".into()]);
    let mut preview = plan(&app, request.clone());
    preview.scope.cases.reverse();
    preview.scope.when.get_mut("region").unwrap().reverse();
    assert!(crate::scope::matches(&request, &preview));
    preview.scope.host.clear();
    assert!(!crate::scope::matches(&request, &preview));
    preview.scope.host = request.host.clone();
    preview.configuration_range.as_mut().unwrap().first += 1;
    assert!(!crate::scope::matches(&request, &preview));
    preview.configuration_range = None;
    assert!(!crate::scope::matches(&request, &preview));
}

#[test]
fn slice_identity_follows_preview_start_frozen_results_and_controls() {
    use airstrike_model::{CommandKind, Job, Run, State};
    let mut app = ready(Access::Operator);
    let preview = plan(&app, sliced());
    app.work.preview(sliced()).unwrap();
    let request = app.work.queue.outgoing.pop_back().unwrap();
    response(&mut app, request, Reply::Plan(Box::new(preview.clone())));
    assert!(app.work.sheet.title.contains(FINAL_ROWS));
    assert!(app.work.sheet.rows[0].detail.contains("before exclusions"));
    press(&mut app, 'M');
    assert!(app.work.sheet.title.contains(FINAL_ROWS));
    press(&mut app, '\u{1b}');
    press(&mut app, 's');
    assert!(render(&mut app, 105, 28).contains(FINAL_ROWS));
    press(&mut app, 'y');
    let start = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = &start.operation else {
        panic!()
    };
    let Change::Start(body) = &write.change else {
        panic!()
    };
    assert_eq!(body.scope, sliced());
    assert_eq!(body.digest, preview.digest);
    let id = Uuid::new_v4();
    let job = Uuid::new_v4();
    let run = Run {
        id,
        target_id: preview.target_id,
        plan: preview,
        revision: 8,
        status: State::Finished,
        jobs: vec![Job {
            id: job,
            status: State::Finished,
            ..Default::default()
        }],
        ..Default::default()
    };
    response(&mut app, start, Reply::Started(Box::new(run)));
    assert!(app.work.sheet.subtitle.contains(FINAL_ROWS));
    press(&mut app, 'p');
    assert!(app.work.sheet.title.contains(FINAL_ROWS));
    press(&mut app, '5');
    assert!(app.work.sheet.rows[0].title.contains("Slice 3"));
    press(&mut app, '\n');
    press(&mut app, 'Y');
    assert!(render(&mut app, 105, 28).contains(FINAL_ROWS));
    press(&mut app, 'n');
    press(&mut app, '\n');
    assert!(app.work.sheet.subtitle.contains(FINAL_ROWS));
    press(&mut app, 'y');
    let screen = render(&mut app, 105, 28);
    assert!(screen.contains(FINAL_ROWS));
    assert!(screen.contains("Only this job"));
    press(&mut app, 'y');
    let retry = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = retry.operation else {
        panic!()
    };
    let Change::Control(original, control) = &write.change else {
        panic!()
    };
    assert_eq!(
        (*original, control.revision, control.job_id, control.command),
        (id, 8, Some(job), CommandKind::Retry)
    );
}
