use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// A single product-owned layout drives both HTML and Markdown.
pub const TEMPLATE_PATH: &str = "templates/report.json";
pub const DEFAULT_TEMPLATE: &str = include_str!("../templates/report.json");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub schema_version: u32,
    pub revision: u32,
    #[serde(default)]
    pub summary: SummaryLayout,
    #[serde(default)]
    pub report: ReportLayout,
    #[serde(default)]
    pub log: LogLayout,
    #[serde(default)]
    pub duration_unit: DurationUnit,
    #[serde(default = "missing_label")]
    pub missing: String,
    #[serde(default)]
    pub links: Links,
}

fn missing_label() -> String {
    "Not recorded".into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SummaryLayout {
    pub title: String,
    pub group_by: Group,
}

impl Default for SummaryLayout {
    fn default() -> Self {
        Self {
            title: "Run summary".into(),
            group_by: Group::Suite,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReportLayout {
    pub title: String,
    pub group_by: Group,
    /// Extra fields in the attempt table. Identity and outcomes are fixed.
    pub columns: Vec<Column>,
}

impl Default for ReportLayout {
    fn default() -> Self {
        Self {
            title: "Test report".into(),
            group_by: Group::Target,
            columns: vec![Column::NativeId, Column::Duration, Column::Suite],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogLayout {
    pub title: String,
}

impl Default for LogLayout {
    fn default() -> Self {
        Self {
            title: "Event log".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Links {
    pub summary: String,
    pub report: String,
    pub log: String,
    pub evidence: String,
}

impl Default for Links {
    fn default() -> Self {
        Self {
            summary: "Open summary".into(),
            report: "Open detailed report".into(),
            log: "Open event log".into(),
            evidence: "Evidence".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Suite,
    Case,
    Target,
    Operation,
    Outcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    NativeId,
    Duration,
    Target,
    Operation,
    Suite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurationUnit {
    #[default]
    Ms,
    S,
}

impl DurationUnit {
    /// Keep milliseconds exact even when the product prefers seconds.
    pub fn format(self, ms: u64) -> String {
        match self {
            Self::Ms => format!("{ms} ms"),
            Self::S => format!("{}.{:03} s", ms / 1000, ms % 1000),
        }
    }
}

impl Template {
    /// Load a product template from its pinned test repository revision.
    pub fn parse(s: &str) -> Result<Self> {
        let template: Template = serde_json::from_str(s).context("Invalid report template")?;
        template.validate()?;
        Ok(template)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == 1,
            "Unsupported report template schema"
        );
        ensure!(
            self.revision > 0,
            "Report template revision must be positive"
        );
        for (index, column) in self.report.columns.iter().enumerate() {
            ensure!(
                !self.report.columns[..index].contains(column),
                "Duplicate report column"
            );
        }
        for (field, label) in [
            ("summary.title", &self.summary.title),
            ("report.title", &self.report.title),
            ("log.title", &self.log.title),
            ("missing", &self.missing),
            ("links.summary", &self.links.summary),
            ("links.report", &self.links.report),
            ("links.log", &self.links.log),
            ("links.evidence", &self.links.evidence),
        ] {
            ensure!(
                !label.trim().is_empty() && !label.contains(char::is_control),
                "{field} must contain a nonempty single line"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_match_the_product_starter() {
        let template = Template::parse(DEFAULT_TEMPLATE).unwrap();
        assert_eq!(
            template,
            Template::parse(r#"{"schema_version":1,"revision":1}"#).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&template).unwrap(),
            serde_json::from_str::<serde_json::Value>(DEFAULT_TEMPLATE).unwrap()
        );
    }

    #[test]
    fn product_can_set_grouping_labels_and_units() {
        let template = Template::parse(
            &json!({
                "schema_version":1, "revision":4, "duration_unit":"s",
                "summary":{"group_by":"operation"},
                "report":{"columns":["target", "duration"], "group_by":"case"},
                "links":{"evidence":"Trace"}
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(template.summary.group_by, Group::Operation);
        assert_eq!(template.report.columns, [Column::Target, Column::Duration]);
        assert_eq!(template.duration_unit.format(3012), "3.012 s");
        assert_eq!(template.links.evidence, "Trace");
        assert_eq!(template.links.log, "Open event log");
    }

    #[test]
    fn layout_cannot_change_verdicts_or_destinations() {
        for invalid in [
            json!({"schema_version": 2}),
            json!({"revision": 0}),
            json!({"duration_unit":"hours"}),
            json!({"links":{"url":"other"}}),
            json!({"report":{"columns":["duration", "duration"]}}),
            json!({"report":{"columns":["pass_override"]}}),
            json!({"log":{"title":"Event\nlog"}}),
            json!({"summary":{"title":"  "}}),
            json!({"summary":{"hide_failures":true}}),
            json!({"include":"file.html"}),
        ] {
            let mut data = json!({"schema_version":1,"revision":1});
            for (key, value) in invalid.as_object().unwrap() {
                data[key] = value.clone();
            }
            assert!(
                Template::parse(&data.to_string()).is_err(),
                "accepted {invalid}"
            );
        }
        assert!(Template::parse("{}").is_err());
    }
}
