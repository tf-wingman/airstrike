//! Every heading, table and link is emitted to both documents at once.
//! Product and runner strings enter as literal text, never markup.
use crate::{ReportMeta, Template, timeline::markdown};
use airstrike_executor::Outcome;
use std::fmt::{Display, Write};

fn html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[derive(Clone)]
pub(crate) struct Cell {
    md: String,
    html: String,
}

pub(crate) fn text(value: impl Display) -> Cell {
    let value = value.to_string();
    Cell {
        md: markdown(&value),
        html: html(&value),
    }
}

pub(crate) fn verdict(outcome: Outcome) -> Cell {
    use Outcome::*;
    let (icon, class) = match outcome {
        Passed => ("✓", "pass"),
        Failed => ("✕", "fail"),
        Blocked => ("⊘", ""),
        Skipped => ("−", ""),
        Incomplete => ("◐", ""),
        Unverified => ("?", ""),
    };
    Cell {
        md: format!("{icon} {outcome:?}"),
        html: format!(
            r#"<span class="outcome"><b aria-hidden="true" class="{class}">{icon}</b> {outcome:?}</span>"#
        ),
    }
}

pub(crate) fn detail_link(label: &str, index: usize) -> Cell {
    Cell {
        md: format!("[{}](report.md#case-{index})", markdown(label)),
        html: format!(r#"<a href="report.html#case-{index}">{}</a>"#, html(label)),
    }
}

pub(crate) fn artifact(meta: &ReportMeta, path: &str) -> Cell {
    match meta.evidence_url(path) {
        Some(url) => Cell {
            md: format!("[{}]({url})", markdown(path)),
            html: format!(r#"<a download href="{url}">{}</a>"#, html(path)),
        },
        None => text(format!("Unavailable · {path}")),
    }
}

pub(crate) struct Document {
    md: String,
    html: String,
}

impl Document {
    pub fn new(meta: &ReportMeta, template: &Template, detail: bool) -> Self {
        let links = &template.links;
        let (title, other, label, current) = if detail {
            (&template.report.title, "summary", &links.summary, "report")
        } else {
            (&template.summary.title, "report", &links.report, "summary")
        };
        let md = format!(
            "# {} · {}\n\n[{}]({other}.md) · [{}](log.md)\n\n",
            markdown(&meta.product),
            markdown(title),
            markdown(label),
            markdown(&links.log)
        );
        let html = format!(
            r#"<!doctype html>
<html lang="en" data-theme="{}"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{} · {}</title><style>{}</style></head>
<body id="start"><header><nav><strong>AirStrike · {}</strong>
<a href="{other}.html">{}</a><a href="log.md">{}</a><a href="{current}.md">Markdown</a>
</nav></header><main><h1>{}</h1>
"#,
            html(&meta.theme),
            html(&meta.product),
            html(title),
            include_str!("report.css"),
            html(&meta.product),
            html(label),
            html(&links.log),
            html(title)
        );
        Self { md, html }
    }

    pub fn heading(&mut self, title: &str) {
        self.html.push_str(&format!("<h2>{}</h2>\n", html(title)));
        self.md.push_str(&format!("## {}\n\n", markdown(title)));
    }

    pub fn case(&mut self, index: usize, title: &str) {
        writeln!(self.html, r#"<h3 id="case-{index}">{}</h3>"#, html(title)).unwrap();
        writeln!(
            self.md,
            "<a id=\"case-{index}\"></a>\n\n### {}\n",
            markdown(title)
        )
        .unwrap();
    }

    pub fn paragraph(&mut self, value: &str) {
        writeln!(self.html, "<p>{}</p>", html(value)).unwrap();
        writeln!(self.md, "{}\n", markdown(value)).unwrap();
    }

    /// Keep the summary readable when a plan has thousands of omissions.
    /// Native disclosure controls need no scripts. Both files keep every row.
    pub fn breakdown(
        &mut self,
        label: &str,
        headings: &[&str],
        rows: impl IntoIterator<Item = Vec<Cell>>,
    ) {
        let (md_start, html_start) = (self.md.len(), self.html.len());
        let mut count = 0;
        self.table(headings, rows.into_iter().inspect(|_| count += 1));
        if count > 12 {
            let start = format!("<details><summary>{} · {count}</summary>\n\n", html(label));
            for (doc, position) in [(&mut self.md, md_start), (&mut self.html, html_start)] {
                doc.insert_str(position, &start);
                doc.push_str("</details>\n\n");
            }
        }
    }

    pub fn table(&mut self, headings: &[&str], rows: impl IntoIterator<Item = Vec<Cell>>) {
        let mut rows = rows.into_iter().peekable();
        if rows.peek().is_none() {
            return;
        }
        self.html.push_str("<table><thead><tr>");
        self.md.push('|');
        for heading in headings {
            write!(self.html, "<th scope=\"col\">{}</th>", html(heading)).unwrap();
            write!(self.md, " {} |", markdown(heading)).unwrap();
        }
        self.html.push_str("</tr></thead><tbody>\n");
        writeln!(self.md, "\n|{}", "---|".repeat(headings.len())).unwrap();
        for row in rows {
            debug_assert_eq!(row.len(), headings.len());
            self.html.push_str("<tr>");
            self.md.push('|');
            for (heading, cell) in headings.iter().zip(row) {
                write!(
                    self.html,
                    r#"<td data-label="{}">{}</td>"#,
                    html(heading),
                    cell.html
                )
                .unwrap();
                write!(self.md, " {} |", cell.md).unwrap();
            }
            self.html.push_str("</tr>\n");
            self.md.push('\n');
        }
        self.html.push_str("</tbody></table>\n");
        self.md.push('\n');
    }

    pub fn finish(mut self) -> (String, String) {
        self.html
            .push_str("<footer><a href=\"#start\">Back to top</a></footer></main></body></html>\n");
        (self.md, self.html)
    }
}
