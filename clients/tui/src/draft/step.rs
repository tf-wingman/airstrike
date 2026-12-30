//! A case and its initial step are one versioned edit. Select a driver before
//! editing its typed inputs, so switching task kind cannot carry old fields.

use super::*;
use std::sync::Arc;

const DRIVERS: [&str; 6] = ["command", "http", "browser", "script", "agent", "echo"];

pub struct StepDraft {
    draft: Arc<Draft>,
    case: TestCase,
    template: Step,
    index: Option<usize>,
}

impl StepDraft {
    pub fn title(&self, label: &str) -> String {
        if self.draft.key.is_some() && self.case.origin != Origin::Manual {
            format!("{} → manual on edit · {label}", self.case.origin)
        } else {
            label.into()
        }
    }

    pub fn first(draft: Arc<Draft>, mut case: TestCase) -> Self {
        let template = case.steps.pop().unwrap_or_default();
        Self {
            draft,
            case,
            template,
            index: None,
        }
    }

    pub fn existing(detail: &TargetDetail, case_key: &str, step: Option<&str>) -> Result<Self> {
        ensure!(
            Section::Cases.allowed(detail.target.access),
            "Operator access required"
        );
        let case = detail
            .definition
            .cases
            .iter()
            .find(|case| case.key == case_key)
            .context("Test case no longer available")?
            .clone();
        let index = step
            .map(|id| {
                case.steps
                    .iter()
                    .position(|s| s.key == id)
                    .context("Step no longer available")
            })
            .transpose()?;
        let template = index
            .map(|i| case.steps[i].clone())
            .unwrap_or_else(|| Step {
                timeout_ms: 30_000,
                ..Step::default()
            });
        let draft = Arc::new(Draft {
            base: detail.clone(),
            section: Some(Section::Cases),
            key: Some(case_key.into()),
            reason: format!("Edit steps · {case_key}"),
        });
        Ok(Self {
            draft,
            case,
            template,
            index,
        })
    }

    pub fn select(&self) -> Form {
        let kind = if self.index.is_some() {
            json!(self.template.task)["kind"].clone()
        } else {
            json!(DRIVERS[0])
        };
        Form::new(
            self.title(&format!("{} · Choose a step driver", self.case.key)),
            kind,
            vec![
                Entry::new("", "Driver", Kind::choices(&DRIVERS))
                    .help("Choose a task and press Enter to edit its inputs"),
            ],
        )
        .submit_label("Continue")
    }

    pub fn form(&self, driver: &str) -> Result<Form> {
        use Kind::*;
        let mut data = json!(self.template);
        if data["task"]["kind"] != driver {
            data["task"] = match driver {
                "command" => json!({"kind":driver,"command":""}),
                "http" => json!({"kind":driver,"url":"","method":"GET","body":""}),
                "browser" => json!({"kind":driver,"url":"","steps":[],"screenshot":false}),
                "script" => json!({"kind":driver,"script":""}),
                "agent" => json!({"kind":driver,"agent":"","goal":"","rationale":""}),
                "echo" => json!(Task::default()),
                _ => bail!("Unknown driver"),
            };
        }
        let mut fields = vec![];
        if self.index.is_none() {
            fields.push(Entry::new("key", "Step key", Text).required());
        }
        fields.extend([
            Entry::new("name", "Name", Text),
            Entry::new("action", "Operation key", Text).required(),
            Entry::new("behaviors", "Expected behaviors", List)
                .help("Enter expected behavior keys"),
        ]);
        let url = || {
            Entry::new("task.url", "URL", Text)
                .required()
                .help("Use an origin allowed by the Host binding")
        };
        fields.extend(match driver {
            "command" => vec![
                Entry::new("task.command", "Command key", Text)
                    .required()
                    .help("Use a named command from the trusted Host binding"),
            ],
            "http" => vec![
                url(),
                Entry::new(
                    "task.method",
                    "Method",
                    Kind::choices(&["GET", "HEAD", "OPTIONS", "POST", "PUT", "PATCH", "DELETE"]),
                ),
                Entry::new("task.body", "Request body", Multiline),
            ],
            "browser" => vec![
                url(),
                Entry::new("task.steps", "Browser operations", Json).required(),
                Entry::new("task.screenshot", "Screenshot", Toggle),
            ],
            "script" => vec![
                Entry::new("task.script", "Sandbox script", Multiline)
                    .required()
                    .help("Requires a sandbox-enabled binding"),
            ],
            "agent" => vec![
                Entry::new("task.agent", "Test Driver key", Text).required(),
                Entry::new("task.goal", "Goal", Multiline).required(),
                Entry::new("task.rationale", "Rationale", Multiline)
                    .required()
                    .help("What does Agent judgment add here?"),
            ],
            "echo" => vec![
                Entry::new("task.text", "Echo text", Multiline)
                    .help("A smoke check of the testing pipeline"),
                Entry::new("task.delay_ms", "Delay in ms", Number),
            ],
            _ => bail!("Unknown driver"),
        });
        fields.extend([
            Entry::new("requires", "Prerequisite steps", List),
            Entry::new("timeout_ms", "Timeout in ms", Number),
            Entry::new("parser", "Parser key", Text).help("Leave empty for the shipped parser"),
        ]);
        Ok(Form::new(
            self.title(&format!(
                "{} · {driver} step · r{}",
                self.case.key, self.draft.base.target.revision
            )),
            data,
            fields,
        ))
    }

    pub fn save(&self, next: Option<Step>) -> Result<SaveDefinition> {
        let mut case = self.case.clone();
        match (self.index, next) {
            (Some(index), Some(step)) => {
                ensure!(
                    step.key == self.template.key,
                    "Edit the whole test case to rename a step"
                );
                case.steps[index] = step;
            }
            (None, Some(step)) => {
                ensure!(
                    !case.steps.iter().any(|item| item.key == step.key),
                    "Duplicate step key"
                );
                case.steps.push(step);
            }
            (Some(index), None) => {
                ensure!(case.steps.len() > 1, "Keep at least one step");
                case.steps.remove(index);
            }
            (None, None) => bail!("Select an existing step"),
        }
        self.draft.save(json!(case))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail() -> TargetDetail {
        let mut detail = TargetDetail::default();
        detail.target.access = Access::Operator;
        detail.target.revision = 11;
        detail.definition.cases.push(TestCase {
            key: "case".into(),
            steps: vec![Step {
                key: "first".into(),
                action: "read".into(),
                ..Step::default()
            }],
            ..TestCase::default()
        });
        detail
    }

    #[test]
    fn changing_driver_preserves_mappings_and_replaces_the_payload() {
        let mut detail = detail();
        let draft = StepDraft::existing(&detail, "case", Some("first")).unwrap();
        detail.target.revision = 12;
        let command = Step {
            key: "first".into(),
            action: "read".into(),
            task: Task::Command {
                command: "read_record".into(),
            },
            ..Step::default()
        };
        let saved = draft.save(Some(command)).unwrap();
        assert_eq!(saved.revision, 11);
        let step = &saved.definition.cases[0].steps[0];
        assert_eq!(step.action, "read");
        assert!(matches!(&step.task,Task::Command {command} if command=="read_record"));
        assert!(draft.save(None).is_err());
        for driver in DRIVERS {
            assert!(draft.form(driver).is_ok());
        }
    }

    #[test]
    fn appending_checks_stable_keys_before_submission() {
        let detail = detail();
        let draft = StepDraft::existing(&detail, "case", None).unwrap();
        let mut step = detail.definition.cases[0].steps[0].clone();
        assert!(draft.save(Some(step.clone())).is_err());
        step.key = "second".into();
        let record = draft.save(Some(step)).unwrap();
        assert_eq!(record.definition.cases[0].steps.len(), 2);
        assert_eq!(record.definition.cases[0].steps[0].key, "first");
    }
}
