//! Editable records belong to a specific Target revision. Capture it when the
//! form opens, so concurrent edits always produce a server-side conflict.

use crate::editor::{Entry, Form, Kind};
use airstrike_model::*;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
mod step;
pub use step::StepDraft;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Hosts,
    Resources,
    Dimensions,
    Exclusions,
    Actions,
    Behaviors,
    Cases,
    Campaigns,
    Agents,
    Programs,
}

impl Section {
    pub fn collection(self) -> &'static str {
        match self {
            Self::Hosts => "hosts",
            Self::Resources => "resources",
            Self::Dimensions => "dimensions",
            Self::Exclusions => "exclusions",
            Self::Actions => "actions",
            Self::Behaviors => "behaviors",
            Self::Cases => "cases",
            Self::Campaigns => "campaigns",
            Self::Agents => "agents",
            Self::Programs => "programs",
        }
    }

    /// The API and /approve use the singular collection key, independent of
    /// display labels such as "Expected Behavior".
    pub fn protocol_kind(self) -> &'static str {
        let collection = self.collection();
        collection.strip_suffix('s').unwrap_or(collection)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hosts => "Host",
            Self::Resources => "Resource",
            Self::Dimensions => "Parameter",
            Self::Exclusions => "Exclusion",
            Self::Actions => "Operation",
            Self::Behaviors => "Expected Behavior",
            Self::Cases => "Test Case",
            Self::Campaigns => "Campaign",
            Self::Agents => "Agent",
            Self::Programs => "Program",
        }
    }

    pub fn allowed(self, access: Access) -> bool {
        access == Access::Owner
            || (access == Access::Operator && !matches!(self, Self::Hosts | Self::Resources))
    }

    /// These five collections require an owner for Coordinator approval.
    /// The server also protects direct edits to actions, behaviors and cases.
    pub fn owner_approval(self) -> bool {
        matches!(
            self,
            Self::Hosts | Self::Resources | Self::Dimensions | Self::Campaigns | Self::Programs
        )
    }

    pub fn origin(self, value: &Value) -> Option<Origin> {
        if matches!(self, Self::Exclusions | Self::Agents) {
            return None;
        }
        Some(match value["origin"].as_str() {
            Some("inferred") => Origin::Inferred,
            Some("approved") => Origin::Approved,
            _ => Origin::Manual,
        })
    }

    pub fn blank(self) -> Value {
        match self {
            Self::Hosts => json!(Host {
                test: true,
                parallelism: 1,
                ..Host::default()
            }),
            Self::Resources => json!(Resource {
                capacity: 1,
                ..Resource::default()
            }),
            Self::Dimensions => json!(Dimension::default()),
            Self::Exclusions => json!(Exclusion::default()),
            Self::Actions => json!(Action::default()),
            Self::Behaviors => json!(Behavior {
                check: Matcher {
                    value: "0".into(),
                    ..Matcher::default()
                },
                ..Behavior::default()
            }),
            Self::Cases => json!(TestCase {
                trials: 1,
                steps: vec![Step {
                    key: "first".into(),
                    timeout_ms: 30_000,
                    ..Step::default()
                }],
                ..TestCase::default()
            }),
            Self::Campaigns => json!(Campaign::default()),
            Self::Agents => json!(Agent {
                model: "gpt-6.1-sol".into(),
                effort: "high".into(),
                ..Agent::default()
            }),
            Self::Programs => json!(Program::default()),
        }
    }

    pub fn find(self, def: &Definition, key: &str) -> Option<Value> {
        macro_rules! item {
            ($field:ident) => {
                def.$field
                    .iter()
                    .find(|item| item.key == key)
                    .map(|item| json!(item))
            };
        }
        match self {
            Self::Hosts => item!(hosts),
            Self::Resources => item!(resources),
            Self::Dimensions => item!(dimensions),
            Self::Exclusions => item!(exclusions),
            Self::Actions => item!(actions),
            Self::Behaviors => item!(behaviors),
            Self::Cases => item!(cases),
            Self::Campaigns => item!(campaigns),
            Self::Agents => item!(agents),
            Self::Programs => item!(programs),
        }
    }

    fn fields(self, create: bool) -> Vec<Entry> {
        use Kind::*;
        let field = Entry::new;
        let mut fields = vec![];
        if create {
            fields.push(
                field("key", "Key", Text).required().help(
                    "Stable identifier, up to 64 letters, digits, dots, underscores or dashes",
                ),
            );
        }
        if self != Self::Exclusions {
            fields.push(field("name", "Name", Text));
        }
        let description = || field("description", "Description", Multiline);
        let notes = || field("notes", "Notes", Multiline);
        let when = || field("when", "Parameters", Json).help(r#"For example {"os":["linux"]}"#);
        let disabled = || field("disabled", "Disabled", Toggle);
        fields.extend(match self {
            Self::Hosts => vec![
                field("binding", "Binding key", Text).help("Use a trusted profile from Bindings. Leave empty to plan only."),
                field("transport", "Connection", Kind::choices(Transport::ALL)),
                field("platform", "Platform", Text), field("architecture", "Architecture", Text),
                field("test", "Test Host", Toggle), field("build", "Build Host", Toggle),
                field("parallelism", "Job slots", Number),
                field("labels", "Capabilities", Json).help(r#"For example {"tier":"gpu"}"#),
                field("capacity", "Capacity", Json).help(r#"For example {"disk":200}"#),
                disabled(), notes(),
            ],
            Self::Resources => vec![
                field("kind", "Type", Text), field("hosts", "Host keys", List).help("Empty allows any Host"),
                field("capacity", "Capacity", Number), field("unit", "Unit", Text), disabled(), notes(),
            ],
            Self::Dimensions => vec![field("values", "Values", List).required()],
            Self::Exclusions => vec![when(), field("reason", "Reason", Text).required(),
                field("invalid", "Invalid", Toggle)],
            Self::Actions => vec![description(), field("precondition", "Precondition", Multiline)],
            Self::Behaviors => vec![
                field("action", "Operation key", Text).required(), description(),
                field("expectation", "Expectation", Kind::choices(Expectation::ALL)),
                field("critical", "Critical", Toggle), when(),
                field("check.field", "Observe", Kind::choices(Field::ALL)),
                field("check.comparison", "Comparison", Kind::choices(Comparison::ALL)),
                field("check.value", "Expected value", Text),
                field("check.pointer", "JSON pointer", Text),
                field("check.judge", "Judge key", Text).help("Use only for assertions that need model judgment"),
                field("check.rubric", "Rubric", Multiline),
            ],
            Self::Cases => vec![
                description(),
                when(), field("tags", "Tags", List),
                field("hosts", "Allowed Hosts", List),
                field("labels", "Host capabilities", Json).help("Capabilities required on every eligible Host"),
                field("claims", "Resource claims", Json),
                field("requires", "Prerequisites", List),
                field("build", "Build", Text), field("fixture", "Fixture", Text),
                field("trials", "Trials", Number),
                field("min_pass", "Required passes", Number).help("Zero requires all trials"),
                field("exclusive", "Exclusive", Toggle), disabled(),
            ],
            Self::Campaigns => vec![description(), field("cases", "Test case keys", List).help("Empty includes all test cases"),
                field("behaviors", "Expected behaviors", List).help("Enter keys or leave empty for all expected behaviors"),
                when(), field("policy", "Coverage", Kind::choices(Coverage::ALL)), field("retired", "Retired", Toggle)],
            Self::Agents => vec![
                field("role", "Role", Kind::choices(AgentRole::ALL)),
                field("provider", "Provider", Kind::choices(Provider::ALL)),
                field("model", "Model", Text).help("Exact model identifier from the provider catalog"),
                field("effort", "Reasoning effort", Text),
                field("instructions", "Instructions", Multiline), disabled(),
            ],
            Self::Programs => vec![
                field("content", "Content", Multiline).required(),
                field("active", "Active", Toggle)
                    .help("Collector, renderer and recovery changes replace the active revision of the same kind"),
            ],
        });
        if self == Self::Cases && !create {
            fields.push(
                field("steps", "Ordered steps", Json)
                    .required()
                    .help("Select a step in test case detail and press w to edit it with a form"),
            );
        }
        if matches!(self, Self::Actions | Self::Behaviors | Self::Cases) {
            fields.push(
                field("origin", "Origin", Kind::choices(Origin::ALL))
                    .help("Edited entries become manual unless you explicitly change the origin."),
            );
            fields.push(field("source", "Source", Text));
        }
        fields
    }
}

pub struct Draft {
    base: TargetDetail,
    section: Option<Section>,
    key: Option<String>,
    reason: String,
}

impl Draft {
    pub fn whole(detail: &TargetDetail, initial: &Definition) -> Result<(Self, Form)> {
        ensure!(
            detail.target.access != Access::Viewer,
            "Operator access required"
        );
        let reason = format!("Edit definition from r{}", detail.target.revision);
        let form =
            Form::new(
                &reason,
                json!(initial),
                vec![Entry::new("", "Definition", Kind::Json).required().help(
                    "Direct edits become manual unless reclassified. Prior plans stay frozen.",
                )],
            );
        Ok((
            Self {
                base: detail.clone(),
                section: None,
                key: None,
                reason,
            },
            form,
        ))
    }

    /// A seed can prefill a new record from a selected Host binding, Program
    /// default or another entry. An existing key always loads its own record.
    pub fn item(
        detail: &TargetDetail,
        section: Section,
        key: Option<&str>,
        seed: Option<Value>,
        raw: bool,
    ) -> Result<(Self, Form)> {
        ensure!(
            section.allowed(detail.target.access),
            "Insufficient Target access"
        );
        let (reason, mut original) = if let Some(key) = key {
            (
                format!("Edit {} · {key}", section.label()),
                section
                    .find(&detail.definition, key)
                    .context("This entry has been removed")?,
            )
        } else {
            ensure!(
                section != Section::Programs || seed.is_some(),
                "Select a shipped default to clone"
            );
            (
                format!("Add {}", section.label()),
                seed.unwrap_or_else(|| section.blank()),
            )
        };
        if key.is_none()
            && let Some(record) = original.as_object_mut()
        {
            // A new copy cannot inherit someone else's endorsement.
            if matches!(
                section,
                Section::Actions | Section::Behaviors | Section::Cases
            ) {
                record.insert("origin".into(), json!(Origin::Manual));
            } else {
                record.remove("origin");
            }
        }
        let fields = if raw {
            vec![Entry::new("", "JSON", Kind::Json).required()]
        } else {
            section.fields(key.is_none())
        };
        let mut title = format!("{reason}   r{}", detail.target.revision);
        if let Some(origin @ (Origin::Inferred | Origin::Approved)) = section.origin(&original) {
            title = format!("{origin} → manual on edit · {title}");
        }
        let form = Form::new(title, original, fields);
        Ok((
            Self {
                base: detail.clone(),
                section: Some(section),
                key: key.map(str::to_owned),
                reason,
            },
            form,
        ))
    }

    pub fn clone_program(detail: &TargetDetail, role: &ProgramRole) -> Result<(Self, Form)> {
        ensure!(
            role.ownership == "default" || (role.ownership == "target" && role.kind == "recovery"),
            "Select a shipped extension or recovery template"
        );
        let kind: ProgramKind = serde_json::from_value(json!(role.kind))?;
        let program = Program {
            name: format!("{} copy", role.name),
            parent: role.key.clone(),
            kind,
            content: role.content.clone(),
            ..Program::default()
        };
        Self::item(detail, Section::Programs, None, Some(json!(program)), false)
    }

    pub fn remove(detail: &TargetDetail, section: Section, key: &str) -> Result<SaveDefinition> {
        let (mut draft, _) = Self::item(detail, section, Some(key), None, true)?;
        draft.reason = format!("Remove {} · {key}", section.label());
        draft.apply(None)
    }

    pub fn save(&self, value: Value) -> Result<SaveDefinition> {
        self.apply(Some(value))
    }

    fn apply(&self, replacement: Option<Value>) -> Result<SaveDefinition> {
        let mut document = json!(self.base.definition);
        if let Some(section) = self.section {
            let items = document[section.collection()]
                .as_array_mut()
                .context("Unknown collection")?;
            let current = self
                .key
                .as_ref()
                .and_then(|id| items.iter().position(|item| item["key"] == *id));
            if let Some(record) = replacement {
                let key = record["key"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .context("Key is required")?;
                if let Some(id) = &self.key {
                    ensure!(
                        key == id,
                        "Use the full definition editor to rename keys and their references together"
                    );
                } else {
                    ensure!(
                        !items.iter().any(|item| item["key"] == key),
                        "This key already exists"
                    );
                }
                if section == Section::Programs
                    && record["active"] == true
                    && record["kind"] != "parser"
                {
                    for item in items
                        .iter_mut()
                        .filter(|item| item["kind"] == record["kind"])
                    {
                        item["active"] = json!(false);
                    }
                }
                if let Some(index) = current {
                    items[index] = record;
                } else {
                    items.push(record);
                }
            } else if let Some(index) = current {
                items.remove(index);
            } else {
                bail!("This entry has been removed");
            }
        } else {
            document = replacement.context("Missing definition")?;
        }
        let definition: Definition = serde_json::from_value(document)?;
        if self.base.target.access != Access::Owner {
            ensure!(
                definition.hosts == self.base.definition.hosts
                    && definition.resources == self.base.definition.resources,
                "Only Target owners can modify Hosts and Resources"
            );
        }
        ensure!(definition != self.base.definition, "No changes to save");
        Ok(SaveDefinition {
            revision: self.base.target.revision,
            definition,
            reason: self.reason.clone(),
        })
    }
}

pub fn target_form(existing: Option<&Target>) -> Form {
    let mut fields = vec![
        Entry::new("name", "Name", Kind::Text).required(),
        Entry::new("source", "Source", Kind::Text).help("Path or URL as seen by the server"),
        Entry::new("source_revision", "Source revision", Kind::Text)
            .help("Commit, tag or build identifier"),
        Entry::new("description", "Description", Kind::Multiline),
    ];
    if let Some(target) = existing {
        fields.push(Entry::new("archived", "Archived", Kind::Toggle));
        Form::new(
            format!("Edit Target · r{}", target.revision),
            json!(UpdateTarget {
                revision: target.revision,
                name: target.name.clone(),
                description: target.description.clone(),
                source: target.source.clone(),
                source_revision: target.source_revision.clone(),
                archived: target.archived,
            }),
            fields,
        )
    } else {
        Form::new("New Target", json!(CreateTarget::default()), fields)
    }
}

pub fn scope_form(scope: &LaunchScope) -> Form {
    let mut policies = vec![String::new()];
    policies.extend(Coverage::ALL.iter().map(ToString::to_string));
    let mut initial = json!(scope);
    initial["slice"] = json!({
        "number": scope.slice.as_ref().map(|s| s.number.to_string()).unwrap_or_default(),
        "rows": scope.slice.as_ref().map(|s| s.rows.to_string()).unwrap_or_default(),
    });
    Form::new(
        "Preview scope",
        initial,
        vec![
            Entry::new("campaign", "Campaign key", Kind::Text)
                .help("Leave blank for the whole Target"),
            Entry::new("host", "Pin test Host", Kind::Text)
                .help("Leave blank for automatic placement"),
            Entry::new("cases", "Test case keys", Kind::List),
            Entry::new("behaviors", "Expected behaviors", Kind::List)
                .help("Enter expected behavior keys"),
            Entry::new("when", "Parameters", Kind::Json),
            Entry::new("policy", "Coverage", Kind::Choice(policies))
                .help("Automatic inherits Campaign policy. Pairwise needs the full grid."),
            Entry::new("seed", "Seed", Kind::Number),
            Entry::new("slice.number", "Slice number", Kind::Text)
                .help("Start at 1. Leave both slice fields empty for the full filtered grid."),
            Entry::new("slice.rows", "Rows per slice", Kind::Text)
                .help("1–16384 filtered configurations before exclusions. Blank uses 64."),
        ],
    )
    .submit_label("Preview")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn target(access: Access) -> TargetDetail {
        TargetDetail {
            target: Target {
                revision: 4,
                access,
                ..Target::default()
            },
            definition: Definition {
                hosts: vec![Host {
                    key: "host".into(),
                    test: true,
                    ..Host::default()
                }],
                campaigns: vec![Campaign {
                    key: "smoke".into(),
                    ..Campaign::default()
                }],
                ..Definition::default()
            },
        }
    }

    #[test]
    fn typed_and_json_edits_preserve_provenance_for_server_correction_and_clear_it_on_copy() {
        let mut detail = target(Access::Owner);
        detail.definition.hosts[0].origin = Some(Origin::Inferred);
        detail.definition.campaigns[0].origin = Some(Origin::Approved);
        for raw in [false, true] {
            let (draft, mut form) =
                Draft::item(&detail, Section::Hosts, Some("host"), None, raw).unwrap();
            assert!(form.title.contains("inferred → manual on edit"));
            let mut record = form.values().unwrap();
            record["name"] = json!("Changed name");
            let saved = draft.save(record).unwrap();
            assert_eq!(saved.definition.hosts[0].origin, Some(Origin::Inferred));
            assert_eq!(saved.definition.campaigns[0].origin, Some(Origin::Approved));
        }
        let mut copy = json!(detail.definition.campaigns[0]);
        copy["key"] = json!("copy");
        let (draft, mut form) =
            Draft::item(&detail, Section::Campaigns, None, Some(copy), false).unwrap();
        let value = form.values().unwrap();
        assert!(value.get("origin").is_none());
        assert_eq!(
            draft.save(value).unwrap().definition.campaigns[1].origin,
            None
        );
    }

    #[test]
    fn draft_retains_original_revision_and_rejects_unknown_fields() {
        let mut detail = target(Access::Operator);
        let (draft, _) =
            Draft::item(&detail, Section::Campaigns, Some("smoke"), None, true).unwrap();
        detail.target.revision = 5;
        assert!(draft.save(json!({"key":"new"})).is_err());
        assert!(draft.save(json!({"key":"smoke", "casez":[]})).is_err());
        let body = draft.save(json!({"key":"smoke", "name":"Smoke"})).unwrap();
        assert_eq!(body.revision, 4);
        assert_eq!(body.definition.hosts, detail.definition.hosts);
        assert_eq!(body.definition.campaigns[0].name, "Smoke");
    }

    #[test]
    fn permissions_apply_to_item_and_whole_document_forms() {
        let detail = target(Access::Operator);
        assert!(Draft::remove(&detail, Section::Hosts, "host").is_err());
        let (draft, _) = Draft::whole(&detail, &detail.definition).unwrap();
        assert!(draft.save(json!({})).is_err());
        assert!(
            Draft::remove(&detail, Section::Campaigns, "smoke")
                .unwrap()
                .definition
                .campaigns
                .is_empty()
        );
        assert!(Draft::remove(&target(Access::Viewer), Section::Campaigns, "smoke").is_err());
        assert!(
            Draft::remove(&target(Access::Owner), Section::Hosts, "host")
                .unwrap()
                .definition
                .hosts
                .is_empty()
        );
    }

    #[test]
    fn shipped_program_becomes_an_inactive_copy_and_core_is_read_only() {
        let detail = target(Access::Operator);
        let mut role = ProgramRole {
            ownership: "core".into(),
            key: "summary".into(),
            kind: "renderer".into(),
            content: "{{name}}".into(),
            ..ProgramRole::default()
        };
        assert!(Draft::clone_program(&detail, &role).is_err());
        role.ownership = "default".into();
        let (draft, mut form) = Draft::clone_program(&detail, &role).unwrap();
        form.paste("mine");
        let body = draft.save(form.values().unwrap()).unwrap();
        let copy = &body.definition.programs[0];
        assert_eq!(copy.key, "mine");
        assert_eq!(copy.parent, role.key);
        assert_eq!(copy.content, role.content);
        assert!(!copy.active);
        assert!(detail.definition.programs.is_empty());
    }

    #[test]
    fn toggle_a_host_without_resetting_its_other_fields() {
        let detail = target(Access::Owner);
        let (draft, mut form) =
            Draft::item(&detail, Section::Hosts, Some("host"), None, false).unwrap();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        form.key(key(KeyCode::BackTab));
        form.key(key(KeyCode::BackTab));
        form.key(key(KeyCode::Char(' ')));
        let body = draft.save(form.values().unwrap()).unwrap();
        assert!(body.definition.hosts[0].disabled);
        assert!(body.definition.hosts[0].test);
    }
}
