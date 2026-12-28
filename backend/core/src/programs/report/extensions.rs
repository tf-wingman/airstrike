use super::document::{Encoder, table, text};
use airstrike_model::{Plan, ProgramKind, digest};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub(super) struct Extension<'a> {
    key: &'a str,
    kind: ProgramKind,
    parent: &'a str,
    digest: String,
    configured_steps: Vec<String>,
}

/// Configuration pins are useful even when a job never starts. Do not infer
/// successful invocation from the mere presence of a parser binding.
pub(super) fn extensions(plan: &Plan) -> Vec<Extension<'_>> {
    let assigned: BTreeSet<_> = plan.assignments.iter().map(|a| &a.case).collect();
    let mut bindings = BTreeMap::<_, Vec<String>>::new();
    for case in &plan.definition.cases {
        if !assigned.contains(&case.key) {
            continue;
        }
        for step in &case.steps {
            if !matches!(step.parser.as_str(), "" | "result_parser") {
                bindings
                    .entry(&step.parser)
                    .or_default()
                    .push(format!("{}/{}", case.key, step.key));
            }
        }
    }
    plan.definition
        .programs
        .iter()
        .filter(|p| p.active)
        .map(|p| Extension {
            key: &p.key,
            kind: p.kind,
            parent: &p.parent,
            digest: digest(p),
            configured_steps: bindings.remove(&p.key).unwrap_or_default(),
        })
        .collect()
}

pub(super) fn write(out: &mut impl Encoder, plan: &Plan) {
    table(
        out,
        "Active extensions",
        [
            "Program",
            "Kind",
            "Parent",
            "Configured steps",
            "Revision digest",
        ],
        extensions(plan).into_iter().map(|p| {
            [
                text(p.key),
                text(p.kind),
                text(p.parent),
                text(p.configured_steps.join(", ")),
                text(p.digest),
            ]
        }),
    );
}
