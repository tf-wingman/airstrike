use crate::{ReportMeta, Template};
use airstrike_executor::{Event, RunResult};
use anyhow::Result;
use std::fmt::Write;

// A product label, observation or event is always one literal cell.
pub(crate) fn markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '|' => out.push_str("&#124;"),
            '[' => out.push_str("&#91;"),
            ']' => out.push_str("&#93;"),
            '\n' => out.push_str(" ↵ "),
            '\\' | '`' | '*' | '_' | '!' | '#' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            ch if ch.is_control() => out.extend(ch.escape_default()),
            _ => out.push(ch),
        }
    }
    out
}

// Sort independent workers by time only when it preserves their event order.
// A clock correction delays merge order without changing the timestamp shown.
fn chronological(events: &[Event]) -> Vec<&Event> {
    let mut ordered: Vec<_> = events.iter().map(|e| (e.time, e)).collect();
    ordered.sort_by_key(|(_, e)| (&e.source, e.sequence));
    for i in 1..ordered.len() {
        if ordered[i].1.source == ordered[i - 1].1.source {
            ordered[i].0 = ordered[i].0.max(ordered[i - 1].0);
        }
    }
    ordered.sort_by_key(|(time, _)| *time);
    ordered.into_iter().map(|(_, event)| event).collect()
}

/// Build a local chronological log without copying events into stored reports.
pub fn render_log(meta: &ReportMeta, result: &RunResult, template: &Template) -> Result<String> {
    template.validate()?;
    let mut log = format!(
        "# {}\n\n[{}](report.md)\n\nTime shows when the controller recorded each event. Use the sequence for order within one worker. Times alone cannot prove cause across workers.\n\n",
        markdown(&template.log.title),
        markdown(&template.links.report)
    );
    if result.events.is_empty() {
        log.push_str("No events were recorded.\n");
        return Ok(log);
    }
    log.push_str("| Controller time (UTC) | Run | Worker | Sequence | Attempt | Case | Variant | Step | Event | Evidence |\n");
    log.push_str("|---|---|---|---:|---:|---|---|---|---|---|\n");
    let missing = markdown(&template.missing);
    let field = |text: &str| {
        if text.is_empty() {
            missing.clone()
        } else {
            markdown(text)
        }
    };
    let run = field(&result.run_id);
    for event in chronological(&result.events) {
        let evidence = match meta.evidence_url(&event.evidence) {
            Some(url) => format!("[{}]({url})", field(&event.evidence)),
            None if event.evidence.is_empty() => missing.clone(),
            None => format!("Unavailable · {}", field(&event.evidence)),
        };
        writeln!(
            log,
            "| {} | {run} | {} | {} | {} | {} | {} | {} | {} | {evidence} |",
            event.time.to_rfc3339(),
            field(&event.source),
            event.sequence,
            if event.attempt == 0 {
                missing.clone()
            } else {
                event.attempt.to_string()
            },
            field(&event.case_id),
            field(&event.variant_id),
            field(&event.step_id),
            field(&event.event),
        )
        .unwrap();
    }
    Ok(log)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_TEMPLATE;
    use serde_json::json;

    #[test]
    fn clock_reversal_does_not_reorder_a_workers_events() {
        let mut result: RunResult = serde_json::from_value(json!({
            "run_id":"R","source_revision":"A","test_revision":"B","state":"completed",
            "results":[], "issues":[], "unknown":[], "events":[],
            "discovered":1,"collected":1,"elapsed_ms":2,"runner_ms":2
        }))
        .unwrap();
        for (source, sequence, second, message) in [
            ("a", 2, "01", "finish"),
            ("b", 1, "02", "other"),
            ("a", 1, "03", "start"),
        ] {
            result.events.push(Event {
                time: format!("2026-09-01T12:30:{second}Z").parse().unwrap(),
                source: source.into(),
                sequence,
                attempt: 1,
                case_id: "rename".into(),
                step_id: "check".into(),
                variant_id: "viewer".into(),
                event: message.into(),
                evidence: "logs/one #1.txt".into(),
            });
        }
        let template = Template::parse(DEFAULT_TEMPLATE).unwrap();
        let log = render_log(&ReportMeta::default(), &result, &template).unwrap();
        assert!(log.contains("| Controller time (UTC) |"));
        assert!(log.find("other").unwrap() < log.find("start").unwrap());
        assert!(log.find("start").unwrap() < log.find("finish").unwrap());
        assert!(log.contains("12:30:01+00:00 | R | a | 2 | 1 | rename | viewer | check | finish"));
        assert!(log.contains("](logs/one%20%231.txt)"));
    }

    #[test]
    fn arbitrary_events_cannot_add_a_link_or_row() {
        let value = markdown("[fake](javascript:alert(1))\n|x| <img onerror=a>&");
        assert!(
            !value.contains("](")
                && !value.contains('<')
                && !value.contains('\n')
                && !value.contains('|')
        );
    }
}
