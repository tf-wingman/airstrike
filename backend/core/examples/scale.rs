//! Bounded in-memory measurements. No workers, provider calls or network traffic.

use airstrike_core::{execution, planner};
use airstrike_model::{LaunchScope, Observation, TargetDetail, Task};
use serde_json::json;
use std::time::Instant;

fn fixture(size: usize) -> TargetDetail {
    let keys = (0..size)
        .map(|i| format!("item-{i:04}"))
        .collect::<Vec<_>>();
    let behaviors = keys
        .iter()
        .map(|key| {
            json!({
                "key": key, "action": "read", "check": {"field": "stdout", "value": key}
            })
        })
        .collect::<Vec<_>>();
    let cases = keys
        .iter()
        .map(|key| {
            json!({
                "key": key,
                "steps": [{"key": "read", "action": "read", "behaviors": [key],
                           "task": {"kind": "echo", "text": key}}]
            })
        })
        .collect::<Vec<_>>();
    serde_json::from_value(json!({
        "target": {"id": "0195b4c8-7a11-7000-8000-000000000001", "revision": 1},
        "definition": {
            "hosts": [{"key": "single", "test": true, "binding": "local", "parallelism": 1}],
            "actions": [{"key": "read"}], "behaviors": behaviors, "cases": cases
        }
    }))
    .unwrap()
}

fn sample(target: &TargetDetail) -> Result<[u128; 7], String> {
    let start = Instant::now();
    let plan = planner::compile(target, &LaunchScope::default())?;
    let previewed = Instant::now();
    let mut run = execution::create(plan, "benchmark")?;
    let queued = Instant::now();
    assert_eq!(run.jobs.len(), target.definition.cases.len());
    let bytes = serde_json::to_vec(&run).unwrap().len();

    let start_step = Instant::now();
    let first = execution::admit(&mut run, &[])?.ok_or("Expected one ready job")?;
    let admitted = Instant::now();
    assert!(execution::admit(&mut run, &[])?.is_none());
    let scanned = Instant::now();
    assert!(execution::admit(&mut run, &[])?.is_none());
    let rescanned = Instant::now();

    let Task::Echo { text, .. } = &first.step.task else {
        return Err("Expected the synthetic echo".into());
    };
    let observation = Observation {
        step: first.step.key.clone(),
        stdout: text.clone(),
        exit_code: Some(0),
        ..Default::default()
    };
    let before_receipt = Instant::now();
    execution::record(&mut run, &first, observation)?;
    let recorded = before_receipt.elapsed();
    assert_eq!(run.assessment.counts.pass, 1);
    assert_eq!(run.assessment.coverage.evaluated, 1);
    Ok([
        (previewed - start).as_micros(),
        (queued - previewed).as_micros(),
        (admitted - start_step).as_micros(),
        (scanned - admitted).as_micros(),
        (rescanned - scanned).as_micros(),
        recorded.as_micros(),
        bytes as u128,
    ])
}

fn main() -> Result<(), String> {
    println!("cases,preview_us,create_us,admit_us,busy_us,rescan_us,record_us,queued_bytes");
    for size in [8, 128, 512, 2048] {
        let target = fixture(size);
        sample(&target)?;
        let mut samples = Vec::new();
        for _ in 0..7 {
            samples.push(sample(&target)?);
        }
        print!("{size}");
        for column in 0..samples[0].len() {
            samples.sort_unstable_by_key(|row| row[column]);
            print!(",{}", samples[samples.len() / 2][column]);
        }
        println!();
    }
    Ok(())
}

#[test]
fn account_for_the_single_receipt_without_overbooking() {
    sample(&fixture(8)).unwrap();
}

#[test]
fn only_the_requested_slice_of_a_million_combinations_can_launch() {
    let mut target = fixture(1);
    for name in ["source", "destination"] {
        target
            .definition
            .dimensions
            .push(airstrike_model::Dimension {
                key: name.into(),
                values: (0..1024).map(|i| i.to_string()).collect(),
                ..Default::default()
            });
    }
    let all = planner::compile(&target, &LaunchScope::default()).unwrap();
    assert!(all.truncated);
    assert!(execution::create(all, "benchmark").is_err());

    let guide = include_str!("../../../docs/scale.md");
    let (_, example) = guide.split_once("```json\n").unwrap();
    let (selector, _) = example.split_once("```").unwrap();
    let scope: LaunchScope = serde_json::from_str(selector).unwrap();
    let slice = planner::compile(&target, &scope).unwrap();
    assert!(!slice.truncated);
    assert!(slice.warnings.iter().any(|w| w.contains("unknown")));
    assert_eq!(slice.obligations.len(), 2);
    assert_eq!(execution::create(slice, "benchmark").unwrap().jobs.len(), 2);
}
