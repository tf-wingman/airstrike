use super::*;
use crate::wire::{Operation, Reply, Request, Snapshot};
use airstrike_model::{Access, Agent, Assignment, Host, Me, Plan, Target, TargetDetail};
use ratatui::{Terminal, backend::TestBackend};

mod calibration;
mod chat;
mod matrices;
mod scopes;

fn press(app: &mut App, c: char) {
    let code = match c {
        '\n' => KeyCode::Enter,
        '\u{1b}' => KeyCode::Esc,
        _ => KeyCode::Char(c),
    };
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn response(app: &mut App, request: Request, reply: Reply) {
    app.receive(Completion {
        request,
        result: Ok(reply),
    });
}

fn ready(access: Access) -> App {
    let server = airstrike_sdk::DEFAULT_URL.to_owned();
    let client = Client::new(&server, "test-session").unwrap();
    let mut app = App::new(
        server,
        Some(client),
        None,
        Theme::MaterialLight,
        Depth::Mono,
    )
    .unwrap();
    let request = app.work.queue.outgoing.pop_front().unwrap();
    let target = Target {
        id: Uuid::new_v4(),
        name: "Sample Target".into(),
        source_revision: "sample".into(),
        access,
        revision: 7,
        ..Target::default()
    };
    response(
        &mut app,
        request,
        Reply::Login(Me::default(), Default::default(), vec![target.clone()]),
    );
    press(&mut app, '\n');
    let request = app.work.queue.outgoing.pop_front().unwrap();
    let mut detail = TargetDetail {
        target,
        ..TargetDetail::default()
    };
    detail.definition.hosts.push(Host {
        key: "primary".into(),
        test: true,
        ..Host::default()
    });
    detail.definition.agents.push(Agent {
        key: "coordinator".into(),
        ..Agent::default()
    });
    response(
        &mut app,
        request,
        Reply::Summary(Snapshot {
            detail: Box::new(detail),
            cursor: Some(0),
            ..Default::default()
        }),
    );
    app
}

fn render(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn scoped_start_requires_preview_and_confirm_and_does_not_optimistically_show_a_run() {
    let mut app = ready(Access::Operator);
    press(&mut app, 'h');
    press(&mut app, 's');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Read(Fetch::Plan(scope)) = &request.operation else {
        panic!()
    };
    assert_eq!(scope.host, "primary");
    let plan = Plan {
        target_id: app.work.queue.target().unwrap(),
        revision: 7,
        scope: scope.clone(),
        digest: "plan-fingerprint".into(),
        assignments: vec![Assignment::default()],
        ..Plan::default()
    };
    response(&mut app, request, Reply::Plan(Box::new(plan)));
    assert_eq!(app.work.route.page, Page::Plan(None));
    press(&mut app, 's');
    assert!(!app.work.queue.busy());
    press(&mut app, 'n');
    assert!(!app.work.queue.busy());
    press(&mut app, 's');
    press(&mut app, 'y');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = request.operation else {
        panic!()
    };
    let Change::Start(body) = &write.change else {
        panic!()
    };
    assert_eq!(body.digest, "plan-fingerprint");
    assert_eq!(body.scope.host, "primary");
    assert_eq!(app.work.route.page, Page::Plan(None));
}

#[test]
fn paging_runs_keeps_filters_and_focus_across_refresh_and_counts_all_unfinished_work() {
    use airstrike_model::{RunSummary, State};
    let mut app = ready(Access::Viewer);
    let target_id = app.work.queue.target().unwrap();
    let page = |newest: u128| {
        (1..=newest)
            .rev()
            .take(51)
            .map(|id| RunSummary {
                id: Uuid::from_u128(id),
                target_id,
                revision: 1,
                status: State::Finished,
                hosts: vec!["primary".into()],
                ..Default::default()
            })
            .collect()
    };
    let active = RunSummary {
        id: Uuid::from_u128(1),
        target_id,
        revision: 2,
        status: State::Stopped,
        ..Default::default()
    };
    app.work
        .store
        .history
        .refresh(target_id, page(251), vec![active]);
    press(&mut app, '5');
    assert!(
        app.work
            .sheet
            .subtitle
            .contains("51 runs loaded · 1 unfinished")
    );
    press(&mut app, '/');
    app.paste("primary");
    press(&mut app, '\n');
    assert_eq!(app.work.sheet.rows.len(), 50);
    press(&mut app, 'j');
    press(&mut app, 'n');
    press(&mut app, 'n');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Read(Fetch::MoreRuns(before)) = request.operation else {
        panic!()
    };
    assert_eq!(before, Uuid::from_u128(202));
    assert!(
        !app.work
            .queue
            .outgoing
            .iter()
            .any(|r| matches!(r.operation, Operation::Read(Fetch::MoreRuns(_))))
    );
    response(&mut app, request, Reply::MoreRuns(before, page(201)));
    assert_eq!(app.work.sheet.rows.len(), 100);
    press(&mut app, 'r');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Read(Fetch::Summary {
        opening: false,
        ref active,
    }) = request.operation
    else {
        panic!()
    };
    assert_eq!(active, &[Uuid::from_u128(1)]);
    let snapshot = Snapshot {
        detail: app.work.store.detail.clone().unwrap(),
        runs: page(253),
        extra: vec![RunSummary {
            id: Uuid::from_u128(1),
            target_id,
            revision: 3,
            status: State::Finished,
            ..Default::default()
        }],
        cursor: None,
    };
    response(&mut app, request, Reply::Summary(snapshot));
    assert_eq!(app.work.sheet.rows.len(), 102);
    assert!(
        app.work
            .sheet
            .subtitle
            .contains("103 runs loaded · 0 unfinished")
    );
    let selected = app
        .work
        .sheet
        .selected(&app.work.route.position.cursor)
        .unwrap();
    assert_eq!(selected.id, Uuid::from_u128(250).to_string());
    assert_eq!(app.work.store.history.before, Some(Uuid::from_u128(152)));
}

#[test]
fn known_runs_and_parents_open_outside_loaded_history_and_only_changed_runs_repoll_evidence() {
    use airstrike_model::{Run, RunSummary, State};
    let mut app = ready(Access::Viewer);
    let parent = Uuid::new_v4();
    let run = Run {
        id: Uuid::new_v4(),
        parent_run_id: Some(parent),
        target_id: app.work.queue.target().unwrap(),
        status: State::Running,
        revision: 4,
        ..Default::default()
    };
    press(&mut app, '5');
    press(&mut app, 'G');
    app.paste(&run.id.to_string());
    press(&mut app, '\n');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(matches!(request.operation,Operation::Read(Fetch::FindRun(id)) if id==run.id));
    assert_eq!(app.work.route.page, Page::Runs);
    let mut summary = RunSummary::from(&run);
    response(
        &mut app,
        request,
        Reply::FoundRun(Box::new(summary.clone())),
    );
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(matches!(request.operation,Operation::Read(Fetch::Run(id)) if id==run.id));
    response(&mut app, request, Reply::Run(Box::new(run.clone())));
    assert_eq!(app.work.route.page, Page::Run(run.id));
    app.tick(true);
    assert!(
        !app.work
            .queue
            .outgoing
            .iter()
            .any(|r| matches!(r.operation, Operation::Read(Fetch::Run(_))))
    );
    let requests = &mut app.work.queue.outgoing;
    let index = requests
        .iter()
        .position(|r| matches!(r.operation, Operation::Read(Fetch::Summary { .. })))
        .unwrap();
    let request = requests.remove(index).unwrap();
    summary.revision += 1;
    let fresh = Snapshot {
        detail: app.work.store.detail.clone().unwrap(),
        extra: vec![summary],
        ..Default::default()
    };
    response(&mut app, request, Reply::Summary(fresh));
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(matches!(request.operation,Operation::Read(Fetch::Run(id)) if id==run.id));
    press(&mut app, 'P');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(matches!(request.operation,Operation::Read(Fetch::Run(id)) if id==parent));
    assert_eq!(app.work.route.page, Page::Run(parent));
}

#[test]
fn job_controls_pin_the_selected_scope_and_display_the_acknowledged_successor() {
    use airstrike_model::{CommandKind, Job, Run, State};
    let mut app = ready(Access::Operator);
    let id = Uuid::new_v4();
    let job = Uuid::new_v4();
    let mut run = Box::new(Run {
        id,
        status: State::Running,
        target_id: app.work.queue.target().unwrap(),
        revision: 11,
        plan: Plan {
            revision: 7,
            ..Default::default()
        },
        jobs: vec![Job {
            id: job,
            status: State::Running,
            ..Default::default()
        }],
        ..Default::default()
    });
    app.work.store.put_run(run.clone());
    app.work.open(Page::Run(id));
    press(&mut app, '\n');
    assert_eq!(app.work.route.page, Page::Job(id, job));
    for (key, command, next_state) in [
        ('o', CommandKind::Stop, State::Stopped),
        ('s', CommandKind::Start, State::Running),
        ('o', CommandKind::Stop, State::Stopped),
        ('u', CommandKind::Resume, State::Running),
        ('x', CommandKind::Abort, State::Aborted),
        ('y', CommandKind::Retry, State::Queued),
    ] {
        press(&mut app, key);
        let confirmation = render(&mut app, 110, 25);
        assert!(confirmation.contains(&format!("Job  {job}")));
        assert!(!app.work.queue.busy());
        press(&mut app, 'y');
        let request = app.work.queue.outgoing.pop_back().unwrap();
        let Operation::Write(write) = &request.operation else {
            panic!()
        };
        let Change::Control(original, body) = &write.change else {
            panic!()
        };
        assert_eq!(*original, id);
        assert_eq!(body.job_id, Some(job));
        assert_eq!(body.command, command);
        assert_eq!(body.revision, run.revision);
        assert_eq!(
            app.work.store.run(id).unwrap().jobs[0].status,
            run.jobs[0].status
        );
        if command == CommandKind::Retry {
            assert!(confirmation.contains("linked run"));
            run.id = Uuid::new_v4();
            run.parent_run_id = Some(id);
            run.status = State::Queued;
            run.jobs[0].id = Uuid::new_v4();
        }
        run.revision += 1;
        run.jobs[0].status = next_state;
        response(&mut app, request, Reply::Controlled(id, run.clone()));
    }
    assert_eq!(app.work.route.page, Page::Run(run.id));
    assert_eq!(
        app.work.store.run(id).unwrap().jobs[0].status,
        State::Aborted
    );
}

#[test]
fn modal_keys_only_edit_text_and_esc_restores_the_same_workspace() {
    let mut app = ready(Access::Owner);
    press(&mut app, 'h');
    press(&mut app, 'e');
    assert!(app.dialog.is_some());
    for c in "qc123".chars() {
        press(&mut app, c);
    }
    assert!(!app.quit);
    assert_eq!(app.work.route.page, Page::root(Workspace::Hosts));
    press(&mut app, '\u{1b}');
    assert!(app.dialog.is_some());
    press(&mut app, '\u{1b}');
    assert!(app.dialog.is_none());
    press(&mut app, 'C');
    assert!(
        matches!(app.dialog.as_ref().map(|d|&d.purpose),Some(Purpose::Chat(key, _)) if key=="coordinator")
    );
    press(&mut app, '\u{1b}');
    press(&mut app, '\u{1b}');
    assert_eq!(app.work.route.page, Page::root(Workspace::Hosts));
    assert!(!app.work.queue.busy());
}

#[test]
fn optional_iteration_requires_explicit_confirmation_before_sending_a_message() {
    let mut app = ready(Access::Operator);
    press(&mut app, 'c');
    press(&mut app, 'w');
    assert!(!app.work.queue.busy());
    app.key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
    assert!(render(&mut app, 112, 32).contains("safe to run twice"));
    assert!(!app.work.queue.busy());
    press(&mut app, 'n');
    assert!(app.dialog.is_some());
    assert!(!app.work.queue.busy());
    app.paste("exercise the viewer");
    app.key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
    press(&mut app, 'y');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = request.operation else {
        panic!()
    };
    let Change::Message(body) = &write.change else {
        panic!()
    };
    assert_eq!(body.agent, "coordinator");
    assert_eq!(body.content, "/iterate exercise the viewer");
}

#[test]
fn read_only_keyboard_actions_remain_disabled_in_a_narrow_terminal() {
    let mut app = ready(Access::Viewer);
    press(&mut app, 'h');
    press(&mut app, 'e');
    assert!(app.dialog.is_none());
    assert!(app.work.notice.1.contains("Owner"));
    assert!(!app.work.queue.busy());
    press(&mut app, ' ');
    let menu = render(&mut app, 80, 24);
    assert!(menu.contains("Disabled"));
    assert!(menu.contains("Actions"));
    press(&mut app, '\u{1b}');
    for c in "1234567890".chars() {
        press(&mut app, c);
        for (w, h) in [(32, 10), (80, 24), (132, 34)] {
            let screen = render(&mut app, w, h);
            assert!(screen.contains("AIRSTRIKE"));
            assert!(screen.contains("viewer"));
            assert!(screen.contains("Space actions"));
        }
    }
}

#[test]
fn a_shared_server_opens_the_target_picker_without_a_token_dialog() {
    let url = airstrike_sdk::DEFAULT_URL;
    let mut app = App::new(
        url.into(),
        Some(Client::open(url).unwrap()),
        None,
        Theme::MaterialLight,
        Depth::Mono,
    )
    .unwrap();
    assert!(app.dialog.is_none());
    let request = app.work.queue.outgoing.pop_front().unwrap();
    assert!(matches!(request.operation, Operation::Read(Fetch::Login)));
    let target = Target {
        name: "Shared Target".into(),
        ..Target::default()
    };
    response(
        &mut app,
        request,
        Reply::Login(Me::default(), Default::default(), vec![target]),
    );
    let screen = render(&mut app, 120, 30);
    assert!(screen.contains("Shared Target"));
    assert!(!screen.contains("Access token"));
}

#[test]
fn sign_in_shows_the_origin_without_echoing_secrets_or_path_components() {
    let mut app = App::new(
        "https://test.example:8443/proxy".into(),
        None,
        None,
        Theme::MaterialLight,
        Depth::Mono,
    )
    .unwrap();
    app.paste("private-token");
    let screen = render(&mut app, 120, 30);
    assert!(screen.contains("https://test.example:8443"));
    for secret in ["proxy", "private-token"] {
        assert!(!screen.contains(secret));
    }
}

#[test]
fn invalid_credential_destinations_fail_before_showing_a_token_prompt() {
    for server in [
        "https://name:password@test.example:8443/proxy",
        "https://test.example:8443/proxy?credential=secret",
        "http://test.example",
    ] {
        let error = App::new(server.into(), None, None, Theme::MaterialLight, Depth::Mono)
            .err()
            .expect("invalid origin")
            .to_string();
        for secret in ["password", "proxy", "secret", "test.example"] {
            assert!(!error.contains(secret));
        }
    }
}

#[test]
fn creating_a_case_and_named_command_is_one_versioned_request() {
    let mut app = ready(Access::Operator);
    let key = |app: &mut App, code| app.key(KeyEvent::new(code, KeyModifiers::NONE));
    press(&mut app, '3');
    press(&mut app, 'a');
    app.paste("read-record");
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 84, 20).contains("Choose a step driver"));
    press(&mut app, '\u{1b}');
    assert!(render(&mut app, 84, 20).contains("read-record"));
    key(&mut app, KeyCode::F(2));
    press(&mut app, '\n');
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    app.paste("read");
    key(&mut app, KeyCode::Tab);
    app.paste("readable");
    key(&mut app, KeyCode::Tab);
    app.paste("approved-command");
    assert!(!app.work.queue.busy());
    key(&mut app, KeyCode::F(2));
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = request.operation else {
        panic!()
    };
    let Change::Definition(body) = &write.change else {
        panic!()
    };
    assert_eq!(body.revision, 7);
    let case = &body.definition.cases[0];
    assert_eq!(case.key, "read-record");
    assert_eq!(case.steps[0].behaviors, ["readable"]);
    assert!(
        matches!(&case.steps[0].task, airstrike_model::Task::Command {command} if command=="approved-command")
    );
}
