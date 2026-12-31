//! A compact index can suggest connections between separate batches. Only
//! the ordinary full-case reviewer can propose a procedure.
use super::{CASE_BYTES, Case, Delivery, Review, Stage, digest};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const INSTRUCTIONS: &str = include_str!("handoffs.md");

#[derive(Default)]
struct Page<'a> {
    cases: Vec<(usize, &'a Case)>,
    rows: Vec<Value>,
}

fn pages(groups: &[Review]) -> Result<Vec<Page<'_>>> {
    let mut pages = vec![];
    let mut page = Page::default();
    let mut seen = BTreeSet::new();
    let mut bytes = 2;
    for (batch, group) in groups.iter().enumerate() {
        for case in &group.cases {
            if !seen.insert(&case.id) {
                continue;
            }
            let row = |n: usize| json!([n, batch, case.suite_id, case.title, case.implementation]);
            let size = serde_json::to_vec(&row(page.rows.len()))?.len() + 1;
            if bytes + size > CASE_BYTES {
                pages.push(std::mem::take(&mut page));
                bytes = 2;
            }
            bytes += size;
            page.rows.push(row(page.rows.len()));
            page.cases.push((batch, case));
        }
    }
    pages.push(page);
    pages.retain(|p| p.cases.first().map(|c| c.0) != p.cases.last().map(|c| c.0));
    Ok(pages)
}

impl Page<'_> {
    // Include actions and variants even when the displayed titles are unchanged.
    fn key(&self) -> Result<String> {
        digest(&("handoffs", &self.cases))
    }

    fn resolve(&self, numbers: &[usize]) -> Result<Option<Review>> {
        ensure!(
            (2..=4).contains(&numbers.len()),
            "Expected two to four cases."
        );
        let mut cases = vec![];
        let mut batches = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for number in numbers {
            let (batch, case) = self.cases.get(*number).context("Unknown case number.")?;
            ensure!(seen.insert(number), "Repeated case number.");
            batches.insert(batch);
            cases.push((*case).clone());
        }
        if batches.len() == 1 {
            // The original batch already accounts for this review, including
            // its own gap if the reviewer could not finish.
            return Ok(None);
        }
        ensure!(
            serde_json::to_vec(&cases)?.len() <= CASE_BYTES,
            "Cases exceed the review limit."
        );
        Ok(Some(Review {
            key: digest(&cases)?,
            cases,
            ..Review::default()
        }))
    }
}

pub(super) async fn review(
    ctx: &Stage,
    delivery: &mut Delivery,
    reviewer: &mut Review,
    groups: &[Review],
    keys: &mut BTreeSet<String>,
) -> Result<()> {
    if groups.len() < 2 {
        return Ok(());
    }
    for page in pages(groups)? {
        let key = page.key()?;
        keys.insert(key.clone());
        if delivery.index.reviewed_groups.contains(&key) || ctx.remaining() < 2 {
            continue;
        }
        let limit = (ctx.remaining() - 1).min(groups.len());
        let schema = json!({"type":"object","additionalProperties":false,"required":["groups"],
            "properties":{"groups":{"type":"array","items":{"type":"array","items":{"type":"integer"}}}}});
        let answer = ctx
            .ask(
                "handoffs between procedure groups",
                INSTRUCTIONS,
                &Value::Null,
                &json!({"cases":page.rows,"limit":limit}),
                &schema,
            )
            .await;
        ensure!(!ctx.stopped(), "Procedure review stopped.");
        let Some(proposals) = answer.as_ref().ok().and_then(|r| r["groups"].as_array()) else {
            continue;
        };
        let mut valid = proposals.len() <= limit;
        let mut pending = vec![];
        let mut seen = BTreeSet::new();
        for proposal in proposals.iter().take(limit) {
            let group = serde_json::from_value::<Vec<usize>>(proposal.clone())
                .context("Expected case numbers.")
                .and_then(|numbers| page.resolve(&numbers));
            match group {
                Ok(Some(group)) if seen.insert(group.key.clone()) => pending.push(group),
                Ok(_) => (),
                Err(e) => {
                    valid = false;
                    delivery
                        .index
                        .gaps
                        .push(format!("Handoff review omitted. {e}"));
                }
            }
        }
        reviewer
            .review_groups(ctx, delivery, &mut pending, "handoff")
            .await?;
        if valid && seen.is_subset(&delivery.index.reviewed_groups) {
            delivery.index.reviewed_groups.insert(key);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::tests::fixture;

    fn case(id: &str) -> Case {
        let mut case: Case = serde_json::from_value(fixture().1).unwrap();
        case.id = id.into();
        case
    }

    fn groups() -> [Review; 2] {
        [
            Review {
                cases: vec![case("write"), case("edit")],
                ..Review::default()
            },
            Review {
                cases: vec![case("read"), case("edit")],
                ..Review::default()
            },
        ]
    }

    #[test]
    fn only_distinct_supplied_records_from_separate_batches_reach_review() {
        let groups = groups();
        assert!(pages(&groups[..1]).unwrap().is_empty());
        let page = pages(&groups).unwrap().pop().unwrap();
        assert_eq!(page.rows.len(), 3); // The last batch borrowed one peer.
        for ids in [&[0, 0][..], &[1, 3], &[0], &[0, 2, 0]] {
            assert!(page.resolve(ids).is_err());
        }
        assert!(page.resolve(&[0, 1]).unwrap().is_none());
        let proposed = page.resolve(&[2, 0]).unwrap().unwrap();
        assert_eq!(proposed.cases[0], groups[1].cases[0]);
        assert_eq!(proposed.cases[1], groups[0].cases[0]);
    }

    #[test]
    fn the_short_index_cannot_bypass_review_size_or_reuse_changed_inputs() {
        let mut groups = groups();
        let key = pages(&groups).unwrap()[0].key().unwrap();
        groups[1].cases[0].setup = "a".repeat(CASE_BYTES - 2_000);
        let page = pages(&groups).unwrap().pop().unwrap();
        assert_ne!(key, page.key().unwrap());
        assert!(page.resolve(&[0, 2]).is_err());
    }
}
