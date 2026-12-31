//! A private reviewer list supplies missing behaviors even when all plans agree.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct References {
    critical: Vec<Criterion>,
    #[serde(default)]
    unassessable: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Criterion {
    operation_id: String,
    actor: String,
    variant: String,
    initial_state: String,
    event: String,
    observation: String,
    expected: String,
    prohibited: String,
}

impl References {
    pub fn score(self, indexes: [&Index<'_>; 3]) -> Result<Value> {
        ensure!(
            self.unassessable
                .iter()
                .all(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty()),
            "Every unassessable item needs a reason"
        );
        let mut rows = BTreeMap::new();
        for c in self.critical {
            ensure!(
                !c.operation_id.trim().is_empty()
                    && !c.event.trim().is_empty()
                    && !c.observation.trim().is_empty()
                    && !(c.expected.trim().is_empty() && c.prohibited.trim().is_empty()),
                "Missing critical operation, event, observation or effect"
            );
            let row = Obligation {
                operation_id: c.operation_id,
                actor: c.actor,
                variant: c.variant,
                initial_state: c.initial_state,
                event: c.event,
                observation: c.observation,
                expected: c.expected,
                prohibited: c.prohibited,
                ..Default::default()
            };
            ensure!(
                rows.insert(row.identity(), row).is_none(),
                "Repeated reference identity"
            );
        }
        let mut plans = BTreeMap::new();
        for (label, index) in ["A", "B", "C"].into_iter().zip(indexes) {
            let mut misses = vec![];
            for (id, want) in &rows {
                let reason = match index.rows.get(id.as_str()) {
                    None => "identity absent",
                    Some(actual) if !actual.selected => "omitted",
                    Some(actual)
                        if actual.expected != want.expected
                            || actual.prohibited != want.prohibited =>
                    {
                        "different effect text"
                    }
                    _ => continue,
                };
                misses.push(json!({"id":id,"operation":want.operation_id,"reason":reason}));
            }
            plans.insert(
                label,
                json!({"exact_matches":rows.len()-misses.len(),"misses":misses}),
            );
        }
        Ok(json!({"assessable":rows.len(),"unassessable":self.unassessable,"plans":plans}))
    }
}
