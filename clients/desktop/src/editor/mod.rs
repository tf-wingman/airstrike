//! Revision-bound edits. A draft always carries the definition it started
//! with, even if a later refresh arrives while a user is typing.
use airstrike_model::*;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Kind {
    Host,
    Resource,
    Matrix,
    Dimension,
    Exclusion,
    Action,
    Behavior,
    Case,
    Campaign,
    Agent,
    Program,
    Definition,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Host => "Host",
            Self::Resource => "resource",
            Self::Matrix => "matrix",
            Self::Dimension => "parameter",
            Self::Exclusion => "exclusion",
            Self::Action => "operation",
            Self::Behavior => "expected behavior",
            Self::Case => "test case",
            Self::Campaign => "campaign",
            Self::Agent => "Agent",
            Self::Program => "Program",
            Self::Definition => "definition",
        }
    }

    fn collection(self) -> &'static str {
        match self {
            Self::Host => "hosts",
            Self::Resource => "resources",
            Self::Matrix => "matrices",
            Self::Dimension => "dimensions",
            Self::Exclusion => "exclusions",
            Self::Action => "actions",
            Self::Behavior => "behaviors",
            Self::Case => "cases",
            Self::Campaign => "campaigns",
            Self::Agent => "agents",
            Self::Program => "programs",
            Self::Definition => unreachable!("Editing the whole definition has no collection"),
        }
    }

    fn insert(self, definition: &mut Definition) {
        match self {
            Self::Host => definition.hosts.push(Host {
                parallelism: 1,
                test: true,
                ..Default::default()
            }),
            Self::Resource => definition.resources.push(Resource {
                capacity: 1,
                ..Default::default()
            }),
            Self::Matrix => definition.matrices.push(SpecMatrix {
                product: Some(MatrixProduct {
                    default: ProductIntent::Off,
                    ..Default::default()
                }),
                origin: Some(Origin::Manual),
                ..Default::default()
            }),
            Self::Action => definition.actions.push(Action::default()),
            Self::Behavior => definition.behaviors.push(Behavior {
                check: Matcher {
                    value: "0".into(),
                    ..Default::default()
                },
                ..Default::default()
            }),
            Self::Dimension => definition.dimensions.push(Dimension::default()),
            Self::Exclusion => definition.exclusions.push(Exclusion::default()),
            Self::Case => definition.cases.push(TestCase {
                trials: 1,
                min_pass: 0,
                steps: vec![new_step(1)],
                ..Default::default()
            }),
            Self::Campaign => definition.campaigns.push(Campaign::default()),
            Self::Agent => definition.agents.push(Agent {
                model: "gpt-6.1-sol".into(),
                effort: "high".into(),
                ..Default::default()
            }),
            Self::Program => definition.programs.push(Program::default()),
            Self::Definition => {}
        }
    }
}

fn new_step(number: usize) -> Step {
    Step {
        key: format!("step-{number}"),
        timeout_ms: 30_000,
        ..Default::default()
    }
}

pub struct Editor {
    pub kind: Kind,
    pub revision: i32,
    pub draft: Definition,
    pub reason: String,
    pub error: Option<String>,
    scratch: [String; 2],
    window_id: uuid::Uuid,
    key: Option<String>,
    index: usize,
    json: Option<String>,
    removing: bool,
}

impl Editor {
    pub fn create(target: &TargetDetail, kind: Kind) -> Self {
        let mut draft = target.definition.clone();
        kind.insert(&mut draft);
        let index = if kind == Kind::Definition {
            0
        } else {
            serde_json::to_value(&draft).unwrap()[kind.collection()]
                .as_array()
                .unwrap()
                .len()
                - 1
        };
        let mut editor = Self {
            kind,
            revision: target.target.revision,
            draft,
            index,
            key: None,
            reason: String::new(),
            error: None,
            scratch: Default::default(),
            window_id: uuid::Uuid::new_v4(),
            json: None,
            removing: false,
        };
        if kind == Kind::Definition {
            editor.raw();
        }
        editor
    }

    pub fn existing(target: &TargetDetail, kind: Kind, key: &str) -> Option<Self> {
        if kind == Kind::Definition {
            return None;
        }
        let index = serde_json::to_value(&target.definition).ok()?[kind.collection()]
            .as_array()?
            .iter()
            .position(|item| item["key"] == key)?;
        Some(Self {
            kind,
            index,
            key: Some(key.to_string()),
            revision: target.target.revision,
            draft: target.definition.clone(),
            reason: String::new(),
            error: None,
            scratch: Default::default(),
            window_id: uuid::Uuid::new_v4(),
            json: None,
            removing: false,
        })
    }

    pub fn duplicate(&mut self) -> Result<()> {
        let original = self
            .key
            .as_deref()
            .context("Choose an existing item to duplicate")?;
        let mut value = serde_json::to_value(&self.draft)?;
        let entries = value[self.kind.collection()]
            .as_array_mut()
            .context("Missing collection")?;
        let mut item = entries.get(self.index).context("Missing item")?.clone();
        let mut key = format!("{original}-copy");
        for index in 2.. {
            if !entries.iter().any(|e| e["key"] == key) {
                break;
            }
            key = format!("{original}-copy-{index}");
        }
        item["key"] = key.into();
        if item.get("origin").is_some() {
            // Endorsements and inferred status belong to the original key.
            item["origin"] = serde_json::to_value(Origin::Manual)?;
        }
        if let Some(name) = item["name"].as_str() {
            item["name"] = format!("{name} copy").into();
        }
        if self.kind == Kind::Campaign {
            item["retired"] = false.into()
        }
        if self.kind == Kind::Program {
            item["active"] = false.into()
        }
        let index = entries.len();
        entries.push(item);
        // The same collection limits apply to duplicates and imported JSON.
        self.draft = serde_json::from_value(value)?;
        self.index = index;
        self.json = None;
        self.removing = false;
        self.reason = format!("Duplicate {original}");
        self.key = None;
        Ok(())
    }

    // Read the saved revision, even if the draft reclassifies the item.
    fn correction_origin(&self, saved: &Definition) -> Option<Origin> {
        self.key.as_ref()?;
        let origin = match self.kind {
            Kind::Host => saved.hosts.get(self.index)?.origin,
            Kind::Resource => saved.resources.get(self.index)?.origin,
            Kind::Dimension => saved.dimensions.get(self.index)?.origin,
            Kind::Matrix => saved.matrices.get(self.index)?.origin,
            Kind::Campaign => saved.campaigns.get(self.index)?.origin,
            Kind::Program => saved.programs.get(self.index)?.origin,
            Kind::Action => Some(saved.actions.get(self.index)?.origin),
            Kind::Behavior => Some(saved.behaviors.get(self.index)?.origin),
            Kind::Case => Some(saved.cases.get(self.index)?.origin),
            _ => None,
        };
        origin.filter(|value| *value != Origin::Manual)
    }

    pub fn restore(target: &TargetDetail, definition: Definition, revision: i32) -> Self {
        let mut editor = Self::create(target, Kind::Definition);
        editor.reason = format!("Restore definition from revision {revision}");
        editor.draft = definition;
        editor.raw();
        editor
    }

    pub fn title(&self) -> String {
        let verb = if self.removing {
            "Remove"
        } else if self.key.is_some() || self.kind == Kind::Definition {
            "Edit"
        } else {
            "Add"
        };
        format!("{verb} {}", self.kind.label())
    }

    fn raw(&mut self) {
        let data = serde_json::to_value(&self.draft).unwrap();
        let selected = if self.kind == Kind::Definition {
            &data
        } else {
            &data[self.kind.collection()][self.index]
        };
        self.json = Some(serde_json::to_string_pretty(selected).unwrap());
    }

    fn parsed(&self) -> Result<Definition> {
        if self.kind == Kind::Definition {
            return Ok(serde_json::from_str(
                self.json.as_deref().context("Missing definition")?,
            )?);
        }
        let mut value = serde_json::to_value(&self.draft)?;
        let records = value[self.kind.collection()]
            .as_array_mut()
            .context("Missing collection")?;
        if self.removing {
            ensure!(self.key.is_some(), "Choose an existing item to remove");
            ensure!(
                self.kind != Kind::Matrix
                    || records.len() > 1
                    || self.draft.cases.iter().all(|c| c.disabled),
                "Disable active test cases before removing the final matrix. Otherwise all applicable combinations would be eligible to run."
            );
            records.remove(self.index);
        } else {
            if let Some(raw) = self.json.as_deref() {
                records[self.index] = serde_json::from_str::<Value>(raw)?;
            }
            let key = records[self.index]["key"]
                .as_str()
                .context("Provide a key")?;
            ensure!(!key.trim().is_empty(), "Provide a key");
            if let Some(previous) = &self.key {
                ensure!(
                    key == previous,
                    "The key is stable. Duplicate the item to choose a different key."
                );
            }
            ensure!(
                !records
                    .iter()
                    .enumerate()
                    .any(|(index, item)| index != self.index && item["key"] == key),
                "The key {key} is already in use"
            );
        }
        let definition: Definition = serde_json::from_value(value)?;
        if self.kind == Kind::Matrix && !self.removing {
            let matrix = &definition.matrices[self.index];
            ensure!(!matrix.name.trim().is_empty(), "Provide a matrix name");
            let profiles = MatrixProfiles::new(&matrix.profiles).map_err(anyhow::Error::msg)?;
            ensure!(
                matrix.profiles.iter().all(|profile| profile
                    .when
                    .keys()
                    .all(|key| matrix.dimensions.contains(key))),
                "Keep the parameters used by matrix profiles."
            );
            ensure!(
                matrix
                    .variants
                    .iter()
                    .all(|row| profiles.matches(&row.config)),
                "A configuration falls outside the supported matrix profiles."
            );
            if let Some(product) = &matrix.product {
                ensure!(
                    matrix.variants.is_empty(),
                    "Choose either all combinations or handpicked rows."
                );
                let index = matrix
                    .product_index(&definition, &Filters::new())
                    .map_err(anyhow::Error::msg)?;
                ensure!(
                    product
                        .overrides
                        .keys()
                        .all(|config| index.contains(config)),
                    "A decision falls outside the supported matrix configurations."
                );
            }
            let changes = matrix::incompatible(matrix);
            ensure!(
                changes == (0, 0),
                "Review and remove incompatible configurations and cell decisions in Fields before saving."
            );
        }
        Ok(definition)
    }

    pub fn prepare(&self) -> Result<SaveDefinition> {
        let definition = self.parsed()?;
        let reason = self.reason.trim();
        Ok(SaveDefinition {
            revision: self.revision,
            definition,
            reason: if reason.is_empty() {
                self.title()
            } else {
                reason.into()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> TargetDetail {
        TargetDetail {
            target: Target {
                revision: 4,
                ..Default::default()
            },
            definition: Definition {
                campaigns: vec![Campaign {
                    key: "smoke".into(),
                    name: "Smoke".into(),
                    cases: vec!["hello".into()],
                    retired: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        }
    }

    #[test]
    fn duplication_at_capacity_reports_the_limit_and_preserves_the_selected_item() {
        let mut target = target();
        for i in 1..definition_limits::CAMPAIGNS {
            target.definition.campaigns.push(Campaign {
                key: format!("batch-{i}"),
                ..Default::default()
            });
        }
        let mut editor = Editor::existing(&target, Kind::Campaign, "smoke").unwrap();
        assert!(editor.duplicate().is_err());
        assert_eq!(editor.key.as_deref(), Some("smoke"));
        assert_eq!(editor.index, 0);
        assert_eq!(editor.draft, target.definition);
    }

    #[test]
    fn stale_drafts_keep_their_revision_and_original_siblings() {
        let mut target = target();
        let mut editor = Editor::create(&target, Kind::Host);
        target.target.revision += 1;
        target.definition.campaigns.clear();
        assert!(editor.prepare().is_err());
        editor.draft.hosts[0].key = "runner".into();
        let payload = editor.prepare().unwrap();
        assert_eq!(payload.revision, 4);
        assert_eq!(payload.definition.campaigns[0].key, "smoke");
        assert_eq!(payload.definition.hosts[0].parallelism, 1);
        assert!(target.definition.hosts.is_empty());
    }

    #[test]
    fn raw_item_cannot_change_its_key_or_smuggle_sibling_changes() {
        let target = target();
        let mut editor = Editor::existing(&target, Kind::Campaign, "smoke").unwrap();
        editor.json = Some(r#"{"key":"other"}"#.into());
        assert!(editor.prepare().is_err());
        editor.json = Some(r#"{"key":"smoke","hosts":[]}"#.into());
        assert!(editor.prepare().is_err());
        editor.json = Some(r#"{"key":"smoke","name":"Edited"}"#.into());
        assert_eq!(
            editor.prepare().unwrap().definition.campaigns[0].name,
            "Edited"
        );
        editor.removing = true;
        assert!(editor.prepare().unwrap().definition.campaigns.is_empty());
    }

    #[test]
    fn corrections_show_the_saved_origin_in_all_attributed_forms() {
        for kind in [
            Kind::Action,
            Kind::Behavior,
            Kind::Case,
            Kind::Campaign,
            Kind::Host,
            Kind::Resource,
            Kind::Dimension,
            Kind::Matrix,
            Kind::Program,
        ] {
            let mut data = serde_json::json!({});
            data[kind.collection()] = serde_json::json!([{"key":"sample","origin":"approved"}]);
            let target = TargetDetail {
                definition: serde_json::from_value(data).unwrap(),
                ..Default::default()
            };
            let mut editor = Editor::existing(&target, kind, "sample").unwrap();
            editor.draft = Definition::default();
            assert_eq!(
                editor.correction_origin(&target.definition),
                Some(Origin::Approved)
            );
        }
    }

    #[test]
    fn a_program_copy_is_inactive_and_has_no_inherited_approval() {
        let mut target = target();
        target.definition.programs.push(Program {
            key: "report".into(),
            active: true,
            origin: Some(Origin::Approved),
            ..Default::default()
        });
        let mut editor = Editor::existing(&target, Kind::Program, "report").unwrap();
        assert_eq!(
            editor.correction_origin(&target.definition),
            Some(Origin::Approved)
        );
        editor.duplicate().unwrap();
        assert_eq!(editor.correction_origin(&target.definition), None);
        let new = editor.prepare().unwrap().definition;
        assert_eq!(new.programs[0], target.definition.programs[0]);
        assert_eq!(new.programs[1].origin, Some(Origin::Manual));
        assert!(!new.programs[1].active);
    }

    #[test]
    fn duplication_takes_new_identity_without_retiring_or_replacing_original() {
        let mut target = target();
        target.definition.campaigns[0].origin = Some(Origin::Inferred);
        let mut editor = Editor::existing(&target, Kind::Campaign, "smoke").unwrap();
        assert_eq!(
            editor.correction_origin(&target.definition),
            Some(Origin::Inferred)
        );
        editor.duplicate().unwrap();
        let new = editor.prepare().unwrap().definition;
        assert_eq!(new.campaigns[0], target.definition.campaigns[0]);
        assert_eq!(new.campaigns[1].origin, Some(Origin::Manual));
        assert_eq!(new.campaigns[1].key, "smoke-copy");
        assert_eq!(new.campaigns[1].cases, ["hello"]);
        assert!(!new.campaigns[1].retired);
        editor.draft.campaigns[1].key = "smoke".into();
        assert!(editor.prepare().is_err());
    }
}

mod case;
mod form;
mod matrix;
pub use form::{EditorAction, FormData, SaveState};
