//! Keep the canonical result within its share of the run response.
//! Full evidence and matcher definitions remain available separately.
use airstrike_model::Assessment;

const MAX_BYTES: usize = 12 * 1024 * 1024;
const SUFFIX: &str = "… [truncated]";

pub(super) fn fit(assessment: &mut Assessment) {
    // Fixed fields include UUIDs, <=64-byte ASCII keys, dispositions,
    // punctuation and counts. The serialized worst case is tested below.
    let checks = assessment.checks.len();
    let cells = assessment.cells.len();
    let fixed = 1024 + 512 * checks + 256 * cells;
    let slots = (3 * checks + cells).max(1);
    let limit = MAX_BYTES.saturating_sub(fixed) / slots;
    for result in &mut assessment.checks {
        clip(&mut result.expected, limit);
        clip(&mut result.actual, limit);
        clip(&mut result.reason, limit);
    }
    for cell in &mut assessment.cells {
        clip(&mut cell.reason, limit);
    }
}

fn clip(text: &mut String, limit: usize) {
    if text.len() * 6 <= limit {
        return;
    }
    // JSON control escapes can expand to six bytes each. UTF-8 is literal.
    let mut bytes = 0;
    let mut keep = 0;
    for (index, byte) in text.bytes().enumerate() {
        bytes += match byte {
            0..=31 => 6,
            b'"' | b'\\' => 2,
            _ => 1,
        };
        if bytes > limit {
            text.truncate(text.floor_char_boundary(keep));
            text.push_str(SUFFIX);
            return;
        }
        if bytes + SUFFIX.len() <= limit {
            keep = index + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::{MAX_OBLIGATIONS, MAX_TRIAL_CHECKS};
    use airstrike_model::*;
    use uuid::Uuid;

    #[test]
    fn bound_serialized_size_with_control_bytes_and_multibyte_text() {
        let key = "x".repeat(64);
        let check = CheckResult {
            key: key.clone(),
            assignment_key: key.clone(),
            step: key.clone(),
            behavior: key.clone(),
            trial_id: Uuid::now_v7(),
            attempt_id: Some(Uuid::now_v7()),
            verdict: Verdict::Inconclusive,
            provisional: false,
            expected: "đậu".repeat(100),
            actual: "\u{0001}".repeat(512),
            reason: "\"".repeat(512),
        };
        let cell = Cell {
            obligation: key.clone(),
            verdict: Verdict::Inconclusive,
            reason: "\\".repeat(512),
            active: false,
            counts: Counts {
                pass: 8192,
                fail: 8192,
                error: 8192,
                blocked: 8192,
                inconclusive: 8192,
                running: 8192,
                not_run: 8192,
            },
        };
        let mut assessment = Assessment {
            evaluator: super::super::VERSION.into(),
            digest: key,
            checks: vec![check; MAX_TRIAL_CHECKS],
            cells: vec![cell; MAX_OBLIGATIONS],
            ..Default::default()
        };
        fit(&mut assessment);
        assert!(assessment.checks[0].expected.ends_with(SUFFIX));
        assert!(serde_json::to_vec(&assessment).unwrap().len() <= MAX_BYTES);
    }
}
