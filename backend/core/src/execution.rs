//! Schedule frozen assignments and enforce run and job transitions.

mod admission;
mod control;
mod handoff;
mod inputs;
mod launch;
mod lifecycle;
mod placement;
mod receipt;
mod retry;
mod work;

pub use admission::{admit, admit_many};
pub use control::control;
pub use launch::create;
pub use lifecycle::{block_remaining, recover};
pub use placement::{Placement, placement};
pub use receipt::{record, record_many};
pub use retry::authorized as retry_permitted;
pub(crate) use retry::before_response;
pub use work::{Work, pending};

#[cfg(test)]
fn example(steps: &[&str], count: usize, trials: u32) -> airstrike_model::Run {
    use crate::planner;
    use airstrike_model::*;
    let mut plan = Plan {
        target_id: uuid::Uuid::now_v7(),
        compiler: planner::compiler(),
        ..Default::default()
    };
    plan.definition.hosts.push(Host {
        key: "test".into(),
        binding: "local".into(),
        test: true,
        ..Default::default()
    });
    plan.definition.cases.push(TestCase {
        key: "example".into(),
        steps: steps
            .iter()
            .map(|key| Step {
                key: (*key).into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    plan.assignments = (0..count)
        .map(|index| Assignment {
            key: format!("job{index}"),
            case: "example".into(),
            hosts: vec!["test".into()],
            trials,
            min_pass: trials,
            ..Default::default()
        })
        .collect();
    plan.digest = planner::plan_digest(&plan);
    create(plan, "author").unwrap()
}

#[cfg(test)]
mod batch;
#[cfg(test)]
mod scoped;
