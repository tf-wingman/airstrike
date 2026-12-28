use super::new_step;
use crate::inputs::{
    choice, field, filters, labels, multiline, multiple, number, quantities, select, strings,
};
use airstrike_model::*;
use eframe::egui::{self, ComboBox, Ui};

pub(super) fn case(
    ui: &mut Ui,
    d: &mut Definition,
    index: usize,
    scratch: &mut [String; 2],
    bindings: &[Binding],
) {
    let case = &mut d.cases[index];
    multiline(ui, "Purpose", &mut case.description, 2);
    field(ui, "Fixture", &mut case.fixture);
    field(ui, "Build", &mut case.build);
    ui.horizontal(|ui| {
        number(ui, "Trials", &mut case.trials, 0);
        number(ui, "Pass threshold", &mut case.min_pass, 0);
        ui.checkbox(&mut case.exclusive, "Exclusive");
        ui.checkbox(&mut case.disabled, "Disabled");
    });
    filters(ui, &mut case.when, &d.dimensions);
    multiple(
        ui,
        "Eligible Hosts",
        &mut case.hosts,
        d.hosts.iter().map(|item| item.key.as_str()),
    );
    ui.collapsing("Resources, labels & provenance", |ui| {
        labels(ui, &mut case.labels, &mut scratch[0]);
        quantities(ui, "Resource claims", &mut case.claims, &mut scratch[1]);
        strings(ui, "Requirements", &mut case.requires);
        strings(ui, "Tags", &mut case.tags);
        choice(ui, "Origin", &mut case.origin, Origin::ALL);
        field(ui, "Source", &mut case.source);
    });
    ui.separator();
    ui.strong("Ordered steps");
    let count = case.steps.len();
    let mut remove = None;
    let mut reorder = None;
    for (index, step) in case.steps.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Step {}", index + 1));
                if ui
                    .add_enabled(index > 0, egui::Button::new("Move up"))
                    .clicked()
                {
                    reorder = Some((index, index - 1));
                }
                if ui
                    .add_enabled(index + 1 < count, egui::Button::new("Move down"))
                    .clicked()
                {
                    reorder = Some((index, index + 1));
                }
                if ui.button("Remove step").clicked() {
                    remove = Some(index);
                }
            });
            field(ui, "Step key", &mut step.key);
            field(ui, "Step name", &mut step.name);
            select(
                ui,
                "Action",
                &mut step.action,
                d.actions.iter().map(|a| a.key.as_str()),
                "Choose an action",
            );
            multiple(
                ui,
                "Check behaviors",
                &mut step.behaviors,
                d.behaviors
                    .iter()
                    .filter(|b| b.action == step.action)
                    .map(|b| b.key.as_str()),
            );
            number(ui, "Timeout (ms)", &mut step.timeout_ms, 0);
            task(ui, &mut step.task, bindings, &d.agents);
            ui.collapsing("Step requirements and parser", |ui| {
                strings(ui, "Requirements", &mut step.requires);
                select(
                    ui,
                    "Parser",
                    &mut step.parser,
                    d.programs
                        .iter()
                        .filter(|p| p.active && p.kind == ProgramKind::Parser)
                        .map(|p| p.key.as_str()),
                    "Default",
                );
            });
            ui.separator();
        });
    }
    if let Some(index) = remove {
        case.steps.remove(index);
    }
    if let Some((a, b)) = reorder {
        case.steps.swap(a, b);
    }
    if ui.button("+ Add step").clicked() {
        let mut number = case.steps.len() + 1;
        while case.steps.iter().any(|s| s.key == format!("step-{number}")) {
            number += 1;
        }
        case.steps.push(new_step(number));
    }
}

fn task(ui: &mut Ui, task: &mut Task, bindings: &[Binding], agents: &[Agent]) {
    let kind = match task {
        Task::Echo { .. } => "Echo",
        Task::Command { .. } => "Command",
        Task::Http { .. } => "HTTP",
        Task::Browser { .. } => "Browser",
        Task::Script { .. } => "Sandboxed script",
        Task::Agent { .. } => "Agent",
    };
    let mut next = kind;
    ComboBox::from_label("Task type")
        .selected_text(kind)
        .show_ui(ui, |ui| {
            for label in [
                "Echo",
                "Command",
                "HTTP",
                "Browser",
                "Sandboxed script",
                "Agent",
            ] {
                ui.selectable_value(&mut next, label, label);
            }
        });
    if next != kind {
        *task = match next {
            "Command" => Task::Command {
                command: String::new(),
            },
            "HTTP" => Task::Http {
                method: "GET".into(),
                url: String::new(),
                body: String::new(),
            },
            "Browser" => Task::Browser {
                url: String::new(),
                steps: Vec::new(),
                screenshot: false,
            },
            "Sandboxed script" => Task::Script {
                script: String::new(),
            },
            "Agent" => Task::Agent {
                agent: String::new(),
                goal: String::new(),
                rationale: String::new(),
            },
            _ => Task::default(),
        };
    }
    match task {
        Task::Echo { text, delay_ms } => {
            multiline(ui, "Text", text, 2);
            number(ui, "Delay (ms)", delay_ms, 0);
        }
        Task::Command { command } => {
            let mut commands: Vec<_> = bindings
                .iter()
                .flat_map(|b| b.commands.iter().map(String::as_str))
                .collect();
            commands.sort_unstable();
            commands.dedup();
            select(ui, "Bound command", command, commands, "Choose a command");
            ui.weak("Only operator-approved commands can run on an eligible Host.");
        }
        Task::Http { url, method, body } => {
            field(ui, "URL", url);
            field(ui, "Method", method);
            multiline(ui, "Body", body, 3);
        }
        Task::Browser {
            url,
            steps,
            screenshot,
        } => {
            field(ui, "URL", url);
            ui.checkbox(screenshot, "Capture screenshot");
            ui.weak(format!(
                "{} browser steps. Edit the steps array in JSON view.",
                steps.len()
            ));
        }
        Task::Script { script } => {
            ui.weak("This requires a sandbox-enabled binding.");
            multiline(ui, "Script", script, 5);
        }
        Task::Agent {
            agent,
            goal,
            rationale,
        } => {
            select(
                ui,
                "Test driver",
                agent,
                agents
                    .iter()
                    .filter(|a| a.role == AgentRole::TestDriver)
                    .map(|a| a.key.as_str()),
                "Choose a test driver",
            );
            multiline(ui, "Goal", goal, 3);
            multiline(ui, "Why does this case need an Agent?", rationale, 2);
        }
    }
}
