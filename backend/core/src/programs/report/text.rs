use super::document::{self, Encoder, Field, clean};
use crate::programs::heading;
use airstrike_model::Run;
use std::fmt::Write;

struct Text(String);

impl Encoder for Text {
    fn start(&mut self, section: &'static str, headers: &[&'static str]) {
        writeln!(
            self.0,
            "\n{}\n{}",
            section.to_uppercase(),
            headers.join("  |  ")
        )
        .unwrap();
    }

    fn row(&mut self, values: &[Field]) {
        for (i, field) in values.iter().enumerate() {
            if i != 0 {
                self.0.push_str("  |  ");
            }
            self.0.push_str(&field.display());
        }
        self.0.push('\n');
    }

    fn end(&mut self) {}
}

pub(super) fn render(run: &Run) -> Result<String, String> {
    let heading = heading(run)?;
    let verdict = Field::Decision(run.assessment.verdict).display();
    let mut text = Text(format!(
        "AIRSTRIKE  ·  {verdict}\n{}\n",
        clean(&heading.title)
    ));
    if !heading.subtitle.is_empty() {
        writeln!(text.0, "{}", clean(&heading.subtitle)).unwrap();
    }
    document::write(&mut text, run);
    Ok(text.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Program, ProgramKind, Verdict};

    #[test]
    fn report_uses_frozen_campaign_and_scope() {
        use airstrike_model::{Campaign, Coverage};
        let mut run = Run::default();
        run.plan.scope.host = "linux".into();
        run.plan.scope.campaign = "quick".into();
        run.plan.definition.campaigns.push(Campaign {
            key: "quick".into(),
            policy: Coverage::Boundary,
            ..Default::default()
        });
        let report = render(&run).unwrap();
        assert!(report.contains("Host  |  linux"));
        assert!(report.contains("Campaign  |  quick"));
        assert!(report.contains("Policy  |  boundary"));
        run.plan.scope.policy = Some(Coverage::Pairwise);
        assert!(render(&run).unwrap().contains("Policy  |  pairwise"));
    }

    #[test]
    fn heading_changes_cannot_replace_the_recorded_verdict() {
        let mut run = Run::default();
        run.assessment.verdict = Verdict::Fail;
        run.assessment.counts.fail = 1;
        run.plan.definition.programs.push(Program {
            kind: ProgramKind::Renderer,
            active: true,
            content: r#"{"title":"Weekly audit"}"#.into(),
            ..Default::default()
        });
        run.plan
            .warnings
            .push("incomplete\n\x1b[31m\u{202E}".into());
        let report = render(&run).unwrap();
        assert!(report.starts_with("AIRSTRIKE  ·  FAIL\nWeekly audit"));
        assert!(report.contains("Official verdict  |  FAIL"));
        assert!(report.contains("incomplete\\n"));
        assert!(!report.contains(['\x1b', '\u{202E}']));
    }
}
