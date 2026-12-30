use super::*;
use airstrike_model::{Campaign, ConfigurationRange, ConfigurationSlice, Coverage, LaunchScope};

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

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn scope_editor(app: &mut App) {
    press(app, 'S');
    key(app, KeyCode::BackTab);
    key(app, KeyCode::BackTab);
    assert!(render(app, 100, 25).contains("Slice number"));
}

#[test]
fn capability_and_scope_labels_keep_the_original_payload_keys() {
    let mut app = ready(Access::Owner);
    app.work.store.detail.as_mut().unwrap().definition.hosts[0]
        .labels
        .insert("tier".into(), "gpu".into());
    press(&mut app, 'h');
    press(&mut app, 'e');
    assert!(render(&mut app, 94, 28).contains("Capabilities"));
    let host = app.dialog.as_mut().unwrap().form.values().unwrap();
    assert_eq!(host["labels"]["tier"], "gpu");
    press(&mut app, '\x1b');
    press(&mut app, 'S');
    let screen = render(&mut app, 94, 28);
    for label in ["Test case keys", "Expected behaviors", "Parameters"] {
        assert!(screen.contains(label), "{label} in {screen}");
    }
    let scope = app.dialog.as_mut().unwrap().form.values().unwrap();
    assert_eq!(scope["host"], "primary");
    for key in ["cases", "behaviors", "when"] {
        assert!(scope.get(key).is_some());
    }
}

#[test]
fn advanced_slices_preserve_target_host_or_campaign_selections_on_reopen() {
    for workspace in ['1', 'h', '4'] {
        let mut app = ready(Access::Operator);
        app.work
            .store
            .detail
            .as_mut()
            .unwrap()
            .definition
            .campaigns
            .push(Campaign {
                key: "smoke".into(),
                ..Default::default()
            });
        press(&mut app, workspace);
        scope_editor(&mut app);
        app.paste("3");
        key(&mut app, KeyCode::F(2));
        let first = app.work.queue.outgoing.pop_back().unwrap();
        let Operation::Read(Fetch::Plan(scope)) = &first.operation else {
            panic!()
        };
        assert_eq!(scope.slice, sliced().slice);
        assert_eq!(scope.campaign, if workspace == '4' { "smoke" } else { "" });
        assert_eq!(scope.host, if workspace == 'h' { "primary" } else { "" });
        let expected = scope.clone();
        let preview = plan(&app, expected.clone());
        response(&mut app, first, Reply::Plan(Box::new(preview)));
        press(&mut app, 'e');
        key(&mut app, KeyCode::F(2));
        let retry = app.work.queue.outgoing.pop_back().unwrap();
        assert!(
            matches!(retry.operation, Operation::Read(Fetch::Plan(scope)) if scope == expected)
        );
    }
}

#[test]
fn pairwise_requires_an_explicit_compatible_policy_or_an_unsliced_scope() {
    let mut app = ready(Access::Operator);
    app.work
        .store
        .detail
        .as_mut()
        .unwrap()
        .definition
        .campaigns
        .push(Campaign {
            key: "smoke".into(),
            policy: Coverage::Pairwise,
            ..Default::default()
        });
    let mut direct = sliced();
    direct.campaign.clear();
    direct.policy = Some(Coverage::Pairwise);
    assert!(app.work.preview(direct).is_err());
    press(&mut app, '4');
    scope_editor(&mut app);
    app.paste("2");
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 25).contains("Pairwise needs the full grid"));
    assert!(!app.work.queue.previewing());
    key(&mut app, KeyCode::BackTab);
    key(&mut app, KeyCode::BackTab);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Read(Fetch::Plan(scope)) = request.operation else {
        panic!()
    };
    assert_eq!(scope.policy, Some(Coverage::Exhaustive));
    assert_eq!(scope.slice.unwrap().number, 2);
}

#[test]
fn slice_form_handles_exact_bounds_and_preserves_dimension_filters() {
    let mut selection = sliced();
    selection
        .when
        .insert("mode".into(), vec!["first".into(), "other".into()]);
    let parse = |number: &str, rows: &str| {
        let mut form = crate::draft::scope_form(&selection);
        let mut value = form.values().unwrap();
        value["slice"] = json!({"number":number,"rows":rows});
        crate::scope::from_form(value)
    };
    let largest = parse("4294967295", "16384").unwrap();
    assert_eq!(largest.when, selection.when);
    assert_eq!(
        largest.slice,
        Some(ConfigurationSlice {
            number: u32::MAX,
            rows: 16384
        })
    );
    assert_eq!(
        parse("1", "1").unwrap().slice,
        Some(ConfigurationSlice { number: 1, rows: 1 })
    );
    assert_eq!(parse("3", "").unwrap(), selection);
    let full = parse("", "").unwrap();
    assert!(full.slice.is_none());
    assert!(json!(full).get("slice").is_none());
    assert_eq!(full.when, selection.when);
    for (number, rows) in [
        ("0", "1"),
        ("4294967296", "1"),
        ("-1", "2"),
        ("1.5", "2"),
        ("", "32"),
        ("1", "0"),
        ("1", "16385"),
        ("1", "x"),
    ] {
        assert!(parse(number, rows).is_err());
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
    assert!(app.work.sheet.rows[0].detail.contains("different scope"));
    press(&mut app, 'p');
    let retry = app.work.queue.outgoing.pop_back().unwrap();
    assert!(matches!(&retry.operation, Operation::Read(Fetch::Plan(scope)) if *scope == sliced()));
    let accepted = plan(&app, sliced());
    response(&mut app, retry, Reply::Plan(Box::new(accepted.clone())));
    assert_eq!(app.work.store.launchable(), Some(&accepted));
    assert!(app.work.store.preview_error.is_none());
    assert!(app.work.visible_notice().is_none());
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
