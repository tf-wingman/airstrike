use super::document::{self, Encoder, Field, clean};
use crate::programs::{heading, template::Accent};
use airstrike_model::Run;
use std::fmt::Write;

/// Only fixed tags, enum names and generated IDs enter markup directly.
fn escape(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => encoded.push_str("&amp;"),
            '<' => encoded.push_str("&lt;"),
            '>' => encoded.push_str("&gt;"),
            '"' => encoded.push_str("&quot;"),
            '\'' => encoded.push_str("&#39;"),
            _ => encoded.push(c),
        }
    }
    encoded
}

#[derive(Default)]
struct Html {
    nav: String,
    body: String,
    labels: Vec<&'static str>,
}

impl Encoder for Html {
    fn start(&mut self, section: &'static str, headers: &[&'static str]) {
        // Existing report links address the assertions section by its original ID.
        let id = match section {
            "Assertions" => "checks".into(),
            _ => section.to_ascii_lowercase().replace(' ', "-"),
        };
        let heading = escape(section);
        write!(self.nav, "<a href=\"#{id}\">{heading}</a>").unwrap();
        write!(
            self.body,
            "<section id=\"{id}\"><h2 id=\"{id}-heading\">{heading}</h2>\
            <table aria-labelledby=\"{id}-heading\"><thead><tr>"
        )
        .unwrap();
        self.labels = headers.to_vec();
        for label in headers {
            write!(self.body, "<th scope=\"col\">{}</th>", escape(label)).unwrap();
        }
        self.body.push_str("</tr></thead><tbody>");
    }

    fn row(&mut self, values: &[Field]) {
        let body = &mut self.body;
        match values.first() {
            Some(Field::Job { number, .. }) => write!(body, "<tr id=\"job-{number}\">").unwrap(),
            Some(Field::Attempt(id)) => write!(body, "<tr id=\"attempt-{id}\">").unwrap(),
            _ => body.push_str("<tr>"),
        }
        for (label, field) in self.labels.iter().zip(values) {
            write!(body, "<td data-label=\"{}\">", escape(label)).unwrap();
            match field {
                Field::Decision(v) => {
                    write!(body, "<strong class=\"{v}\">{}</strong>", field.display()).unwrap()
                }
                Field::AttemptRef(id) => {
                    write!(body, "<a href=\"#attempt-{id}\">{id}</a>").unwrap()
                }
                Field::JobRef { number, .. } => {
                    write!(body, "<a href=\"#job-{number}\">{}</a>", field.display()).unwrap()
                }
                Field::Job { .. } | Field::Attempt(_) => {
                    write!(body, "<code>{}</code>", field.display()).unwrap()
                }
                Field::Text(s) => body.push_str(&escape(s)),
            }
            body.push_str("</td>");
        }
        body.push_str("</tr>");
    }

    fn end(&mut self) {
        self.body.push_str("</tbody></table></section>");
    }
}

pub(super) fn render(run: &Run) -> Result<String, String> {
    let heading = heading(run)?;
    let style = include_str!("../../../../../defaults/report.css");
    let mark = include_str!("../../../../../assets/airstrike.svg");
    let accent = match heading.accent {
        Accent::Indigo => "indigo",
        Accent::Teal => "teal",
        Accent::Slate => "slate",
        Accent::Amber => "amber",
    };
    let title = escape(&clean(&heading.title));
    let subtitle = escape(&clean(&heading.subtitle));
    let decision = run.assessment.verdict;
    let verdict = Field::Decision(decision).display();
    let mut html = Html::default();
    document::write(&mut html, run);
    let mut page = format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'">
<title>AirStrike · {verdict} · {title}</title>
<style>{style}</style>
</head><body class="{accent}" id="top">
<header><div class="masthead"><b><span aria-hidden="true">{mark}</span>AirStrike</b> <strong class="{decision}">{verdict}</strong></div>
<h1>{title}</h1><p>{subtitle}</p></header>
<nav aria-label="Report sections">{}</nav><main>"#,
        html.nav
    );
    page.push_str(&html.body);
    page.push_str("</main><footer><a href=\"#top\">Back to top</a></footer></body></html>");
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Attempt, CheckResult, Job, Program, ProgramKind, Trial};
    use uuid::Uuid;

    #[test]
    fn untrusted_headings_logs_and_checks_never_supply_markup() {
        let mut run = Run::default();
        run.plan.definition.programs.push(Program {
            kind: ProgramKind::Renderer,
            active: true,
            content: r#"{"title":"</title><script>bad()</script>","accent":"teal"}"#.into(),
            ..Default::default()
        });
        run.plan.warnings.push("<svg onload='run()'>".into());
        run.assessment.checks.push(CheckResult {
            actual: r#"<img src="x">&"#.into(),
            ..Default::default()
        });
        let html = render(&run).unwrap();
        for tag in ["<svg onload", "<script", "<img"] {
            assert!(!html.contains(tag));
        }
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("&lt;img src=&quot;x&quot;&gt;&amp;"));
        assert!(html.contains("class=\"teal\""));
    }

    #[test]
    fn unstarted_checks_link_to_the_matching_job_and_trial() {
        let mut run = Run::default();
        run.jobs.push(Job::default());
        let trial = Trial {
            id: Uuid::now_v7(),
            ordinal: 3,
            ..Default::default()
        };
        run.assessment.checks.push(CheckResult {
            trial_id: trial.id,
            assignment_key: "mobile".into(),
            ..Default::default()
        });
        run.jobs.push(Job {
            assignment_key: "mobile".into(),
            trials: vec![trial],
            ..Default::default()
        });
        let html = render(&run).unwrap();
        assert!(html.contains("No attempt"));
        assert!(html.contains("href=\"#checks\">Assertions</a>"));
        assert!(html.contains("id=\"checks\""));
        assert!(html.contains("href=\"#job-2\">Job 2 · trial 3</a>"));
        assert!(html.contains("id=\"job-2\""));
        assert!(!html.contains("href=\"#attempt-"));
    }

    #[test]
    fn link_a_check_to_its_exact_attempt_inside_the_report() {
        let mut run = Run::default();
        let id = Uuid::now_v7();
        run.assessment.checks.push(CheckResult {
            attempt_id: Some(id),
            ..Default::default()
        });
        let attempt = Attempt {
            id,
            ..Default::default()
        };
        let trial = Trial {
            attempts: vec![attempt],
            ..Default::default()
        };
        run.jobs.push(Job {
            trials: vec![trial],
            ..Default::default()
        });
        let html = render(&run).unwrap();
        assert!(html.contains(&format!("href=\"#attempt-{id}\"")));
        assert!(html.contains(&format!("id=\"attempt-{id}\"")));
        assert!(!html.contains("href=\"http"));
    }
}
