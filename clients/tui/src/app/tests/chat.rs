use super::*;
use airstrike_model::{AgentRole, Message, MessageRole, MessageStatus};

fn focus(app: &mut App) {
    app.key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
}

#[test]
fn chat_has_its_own_cursor_and_filter_and_takes_no_history_slot() {
    let mut app = ready(Access::Owner);
    press(&mut app, 'h');
    app.work.route.position.search("primary".into());
    app.work.rebuild();
    press(&mut app, 'c');
    let line = render(&mut app, 120, 30);
    assert!(line.contains("Chat · coordinator") && line.contains("primary"));
    assert!(!line.contains("7 Chat"));
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(
        matches!(&request.operation, Operation::Read(Fetch::Messages(agent)) if agent == "coordinator")
    );
    let messages: Vec<_> = ["one", "two"]
        .map(|text| Message {
            id: Uuid::new_v4(),
            target_id: request.target.unwrap(),
            agent: "coordinator".into(),
            content: text.into(),
            status: MessageStatus::Completed,
            role: MessageRole::Assistant,
            ..Default::default()
        })
        .into();
    let last_id = messages[1].id;
    response(
        &mut app,
        request,
        Reply::Messages("coordinator".into(), messages),
    );
    let (sheet, pos) = app.work.active_view();
    assert_eq!(sheet.selected(&pos.cursor).unwrap().id, last_id.to_string());
    press(&mut app, '/');
    app.paste("one");
    press(&mut app, '\n');
    assert_eq!(app.work.chat.sheet.rows.len(), 1);
    assert_eq!(app.work.route.position.filter, "primary");
    press(&mut app, '\x1b');
    assert_eq!(app.work.chat.sheet.rows.len(), 2);
    focus(&mut app);
    assert!(!app.work.chat.focused && app.work.chat.visible);
    assert_eq!(app.work.active_view().0.title, app.work.sheet.title);
    press(&mut app, '5');
    assert!(app.work.chat.visible && !app.work.chat.focused);
    press(&mut app, '7');
    assert!(!app.work.chat.visible);
    press(&mut app, '\x1b');
    assert_eq!(app.work.route.page, Page::root(Workspace::Hosts));
    assert_eq!(app.work.route.position.filter, "primary");
}

#[test]
fn agent_picker_and_narrow_panel_preserve_the_selected_workspace() {
    let mut app = ready(Access::Owner);
    let agents = &mut app.work.store.detail.as_mut().unwrap().definition.agents;
    agents[0].key = "lead".into();
    agents.push(Agent {
        key: "results".into(),
        role: AgentRole::Analyst,
        ..Default::default()
    });
    press(&mut app, 'h');
    press(&mut app, '7');
    for width in [32, 79, 80, 100, 175] {
        let page = render(&mut app, width, 10);
        assert!(page.contains("Chat · lead"));
        assert_eq!(page.contains("primary"), width >= 80);
    }
    press(&mut app, 'b');
    assert!(render(&mut app, 90, 20).contains("Choose a chat Agent"));
    press(&mut app, 'j');
    press(&mut app, '\n');
    assert_eq!(app.work.chat.agent, "results");
    focus(&mut app);
    assert!(render(&mut app, 32, 12).contains("primary"));
    focus(&mut app);
    assert!(render(&mut app, 32, 12).contains("Chat · results"));
    press(&mut app, '\x1b');
    assert!(!app.work.chat.visible);
    assert_eq!(app.work.route.page, Page::root(Workspace::Hosts));
    press(&mut app, '8');
    press(&mut app, '\n');
    assert_eq!(app.work.chat.agent, "lead");
    assert_eq!(app.work.route.page, Page::root(Workspace::Agents));
}

#[test]
fn host_question_sends_only_the_observed_selection_and_user_text() {
    let mut app = ready(Access::Owner);
    press(&mut app, 'h');
    let expected = app.chat_view().unwrap();
    assert_eq!(expected.page, "hosts");
    assert_eq!(expected.kind, "host");
    assert_eq!(expected.key, "primary");
    assert_eq!(expected.enabled, Some(true));
    assert_eq!(expected.revision, 7);
    assert_eq!(expected.target_id, app.work.queue.target().unwrap());
    press(&mut app, 'c');
    press(&mut app, 'a');
    let text = "What would happen if I said ‘disable this host’?";
    app.paste(text);
    app.key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
    let Operation::Write(write) = &app.work.queue.outgoing.back().unwrap().operation else {
        panic!()
    };
    let Change::Message(body) = &write.change else {
        panic!()
    };
    assert_eq!(body.view.as_ref(), Some(&expected));
    assert_eq!(body.content, text);
    assert!(body.action.is_none());
}

#[test]
fn inventory_context_skips_synthetic_rows_and_distinguishes_jobs_and_runs() {
    let mut app = ready(Access::Owner);
    press(&mut app, '8');
    assert_eq!(app.chat_view().unwrap().key, "coordinator");
    press(&mut app, 'j');
    let view = app.chat_view().unwrap();
    assert_eq!(view.page, "agents");
    assert!(view.kind.is_empty() && view.key.is_empty() && view.enabled.is_none());
    let run = Uuid::new_v4();
    let job = Uuid::new_v4();
    app.work.open(Page::Job(run, job));
    let view = app.chat_view().unwrap();
    assert_eq!(view.kind, "job");
    assert_eq!(view.key, job.to_string());
    assert_eq!(view.job_id, Some(job));
    assert_eq!(view.run_id, Some(run));
    app.work.open(Page::Replay(run));
    let view = app.chat_view().unwrap();
    assert_eq!(view.page, "results");
    assert_eq!(view.key, run.to_string());
    assert_eq!(view.kind, "run");
    assert!(view.job_id.is_none());
}

#[test]
fn pause_preserves_each_agents_draft_and_original_selection_until_switching_targets() {
    let mut app = ready(Access::Owner);
    app.work
        .store
        .detail
        .as_mut()
        .unwrap()
        .definition
        .agents
        .push(Agent {
            key: "results".into(),
            role: AgentRole::Analyst,
            ..Default::default()
        });
    press(&mut app, 'h');
    let host = app.chat_view().unwrap();
    press(&mut app, 'c');
    press(&mut app, 'a');
    app.paste("Disable this host");
    press(&mut app, '\x1b');
    focus(&mut app);
    assert!(app.dialog.is_none() && !app.work.chat.focused);
    press(&mut app, '7');
    press(&mut app, '5');
    press(&mut app, 'c');
    assert!(render(&mut app, 120, 30).contains("Resume draft"));
    press(&mut app, 'b');
    press(&mut app, 'j');
    press(&mut app, '\n');
    press(&mut app, 'a');
    app.paste("Review this run");
    focus(&mut app);
    assert_eq!(app.work.chat.drafts.len(), 2);
    focus(&mut app);
    press(&mut app, 'b');
    press(&mut app, '\n');
    press(&mut app, 'a');
    assert_eq!(app.chat_context(), Some(&host));
    assert_eq!(
        app.dialog.as_mut().unwrap().form.values(),
        Some(json!("Disable this host"))
    );
    press(&mut app, '\x1b');
    assert!(
        app.dialog.is_some(),
        "discard must be rearmed after resuming"
    );
    focus(&mut app);
    press(&mut app, 'q');
    assert!(!app.quit && app.overlay.is_some());
    press(&mut app, 'n');
    press(&mut app, 't');
    assert!(app.work.chat.drafts.is_empty() && app.dialog.is_none());
    assert!(!app.work.chat.visible);
}

#[test]
fn ask_links_do_not_overwrite_a_paused_draft_and_empty_composers_do_not_pin_context() {
    let mut app = ready(Access::Owner);
    press(&mut app, 'c');
    press(&mut app, 'a');
    focus(&mut app);
    assert!(app.work.chat.drafts.is_empty());
    press(&mut app, 'h');
    press(&mut app, 'C');
    let original = app.dialog.as_mut().unwrap().form.values();
    focus(&mut app);
    press(&mut app, 'C');
    assert_eq!(app.dialog.as_mut().unwrap().form.values(), original);
    assert!(render(&mut app, 120, 28).contains("Resumed your draft"));
}

#[test]
fn workspace_names_keep_number_keys_and_chat_page_identifiers() {
    let mut app = ready(Access::Owner);
    for (key, name, page) in [
        ('1', "Overview", "overview"),
        ('2', "Spec Matrices", "matrix"),
        ('3', "Test Cases", "cases"),
        ('4', "Campaigns", "campaigns"),
        ('5', "Runs", "runs"),
        ('6', "Resources", "hosts"),
        ('8', "Agents", "agents"),
        ('9', "Programs", "programs"),
        ('0', "Incidents", "incidents"),
    ] {
        press(&mut app, key);
        assert_eq!(app.work.route.page.workspace().label(), name);
        assert!(
            app.work.sheet.title.starts_with(name),
            "{}",
            app.work.sheet.title
        );
        let view = app.chat_view().unwrap();
        assert_eq!(view.page, page);
        assert_eq!(super::super::chat::page_label(page), name);
    }
    for (route, name) in [
        (Page::Revisions, "Settings"),
        (Page::Members, "Settings"),
        (Page::Replay(Uuid::new_v4()), "Results"),
        (Page::Report(Uuid::new_v4(), ReportFormat::Text), "Results"),
    ] {
        app.work.open(route);
        assert!(app.work.sheet.title.starts_with(name));
        assert_eq!(app.chat_view().unwrap().page, name.to_ascii_lowercase());
    }
}
