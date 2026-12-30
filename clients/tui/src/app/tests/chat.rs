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
