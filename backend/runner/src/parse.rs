use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use serde::Deserialize;
use serde_json::Value;

use crate::{
    Attempt, Observation, Outcome, Parsed, RunProfile, Runner, invocation::identifier, native,
};

#[derive(Deserialize)]
struct Event {
    native_id: String,
    #[serde(default = "first")]
    attempt: u32,
    #[serde(default)]
    trials: u64,
    #[serde(flatten)]
    data: Data,
}

fn first() -> u32 {
    1
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Data {
    Started {
        started: bool,
    },
    Capture {
        step_id: String,
        capture: String,
        actual: Value,
    },
    Check(Observation),
}

impl Data {
    fn valid(&self) -> bool {
        match self {
            Self::Started { started } => *started,
            Self::Capture {
                step_id, capture, ..
            } => identifier(step_id) && identifier(capture),
            Self::Check(check) => identifier(&check.step_id) && identifier(&check.check_id),
        }
    }
}

impl RunProfile {
    /// Join observations to their exact native ID and one-based attempt. No
    /// record is synthesized for tests with no evidence of having started.
    /// Partial records survive malformed output or a missing final report.
    pub fn parse(
        &self,
        selected: &[String],
        stdout: &str,
        report: Option<&str>,
        events: Option<&str>,
    ) -> Parsed {
        let mut result = Parsed::default();
        if let Err(error) = self.execution(selected) {
            result.issues.push(error.to_string());
            return result;
        }
        let parsed = match self.runner {
            Runner::Pytest => native::pytest(selected, report, &mut result),
            Runner::Cargo => native::cargo(stdout, &mut result),
            Runner::Playwright => native::playwright(stdout, &mut result),
        };
        if let Err(error) = parsed {
            result.issues.push(error.to_string());
            // Playwright may report a global teardown error after all test
            // verdicts. A partial report cannot confirm a clean session either.
            result.session_error = self.runner == Runner::Playwright;
            if self.runner == Runner::Pytest {
                native::pytest_interrupted(selected, stdout, &mut result);
            }
        }

        // Key by identity, never output position. A duplicate row is not
        // evidence of a retry. Preserve a recorded failure in either row.
        let allowed: BTreeSet<_> = selected.iter().map(String::as_str).collect();
        let mut indexed = BTreeMap::new();
        for record in result.attempts.drain(..) {
            if !allowed.contains(record.native_id.as_str()) {
                result.unknown.push(record.native_id);
                continue;
            }
            match indexed.entry((record.native_id.clone(), record.attempt)) {
                Entry::Vacant(slot) => {
                    slot.insert(record);
                }
                Entry::Occupied(mut slot) => {
                    result.issues.push(format!(
                        "duplicate result for {} attempt {}",
                        record.native_id, record.attempt
                    ));
                    let previous = slot.get_mut();
                    if previous.outcome != Outcome::Failed {
                        if record.outcome == Outcome::Failed {
                            *previous = record;
                        } else {
                            previous.outcome = Outcome::Unverified;
                            previous.reason = "ambiguous native result".into();
                        }
                    }
                }
            }
        }
        // A retry can only be interpreted with all prior attempt records.
        // Inspect the ordered native rows before adding partial event evidence.
        let mut previous = "";
        let mut count = 0;
        for ((id, attempt), record) in &mut indexed {
            if previous != id {
                previous = id;
                count = 0;
            }
            count += 1;
            if *attempt != count {
                let gap = format!("missing earlier result for {id} attempt {attempt}");
                if record.outcome == Outcome::Passed {
                    record.outcome = Outcome::Unverified;
                    record.reason.clone_from(&gap);
                }
                result.issues.push(gap);
            }
        }
        let mut captures = BTreeSet::new();
        for (line, raw) in events.unwrap_or("").lines().enumerate() {
            let Some(event) = serde_json::from_str::<Event>(raw)
                .ok()
                .filter(|e| e.attempt > 0 && e.data.valid())
            else {
                result.issues.push(format!(
                    "invalid observation at events.jsonl line {}",
                    line + 1
                ));
                continue;
            };
            if !allowed.contains(event.native_id.as_str()) {
                result.unknown.push(event.native_id);
                continue;
            }
            let attempt = indexed
                .entry((event.native_id.clone(), event.attempt))
                .or_insert_with(|| {
                    let mut started = Attempt::new(
                        &event.native_id,
                        Outcome::Incomplete,
                        "missing native verdict",
                    );
                    started.attempt = event.attempt;
                    started
                });
            attempt.started = true;
            attempt.trials = attempt.trials.max(event.trials);
            match event.data {
                Data::Started { .. } => {}
                Data::Check(mut check) => {
                    check.line = line + 1;
                    attempt.observations.push(check);
                }
                Data::Capture {
                    step_id,
                    capture,
                    actual,
                } => {
                    let key = format!("{step_id}.{capture}");
                    if captures.insert((event.native_id, event.attempt, key.clone())) {
                        attempt
                            .capture_offsets
                            .insert(key.clone(), attempt.observations.len());
                        attempt.captures.insert(key, actual);
                    } else {
                        attempt.captures.remove(&key);
                        attempt.capture_offsets.remove(&key);
                        result
                            .issues
                            .push(format!("duplicate capture {key} on line {}", line + 1));
                    }
                }
            }
        }
        result.attempts = indexed.into_values().collect();
        result.unknown.sort();
        result.unknown.dedup();
        if result.attempts.is_empty() && result.issues.is_empty() {
            result
                .issues
                .push("no native results matched the selection".into());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::{Outcome::*, Runner, profile};
    use serde_json::json;

    #[test]
    fn junit_joins_by_full_identity_and_does_not_infer_checks() {
        let selected = [
            "tests/api.py::TestUsers::test_name[a::b]",
            "tests/api.py::test_skip",
            "tests/api.py::test_setup",
        ]
        .map(String::from);
        let xml = r#"<testsuites><testsuite>
          <testcase classname="tests.api" name="test_skip" file="tests/api.py" time="0.000">
             <skipped type="pytest.skip" message="missing fixture"/>
          </testcase>
          <testcase classname="tests.api" name="test_setup"><error message="failed on setup with connection error"/></testcase>
          <testcase classname="tests.api.TestUsers" name="test_name[a::b]" file="tests/api.py" time="0.003" />
          <testcase classname="tests.api.TestUsers" name="test_name[a::b]" file="other/api.py"/>
        </testsuite></testsuites>"#;
        let result = profile(Runner::Pytest).parse(&selected, "", Some(xml), None);
        assert!(result.issues.is_empty());
        assert_eq!(result.unknown, ["tests.api.TestUsers::test_name[a::b]"]);
        let passed = &result.attempts[0];
        assert_eq!(passed.native_id, selected[0]);
        assert_eq!(passed.duration_ms, Some(3));
        assert_eq!(passed.outcome, Passed);
        assert!(passed.observations.is_empty());
        assert_eq!(result.attempts[1].outcome, Blocked);
        assert!(!result.attempts[1].started);
        assert_eq!(result.attempts[2].outcome, Skipped);
        assert_eq!(result.attempts[2].reason, "missing fixture");
    }

    #[test]
    fn pytest_call_and_teardown_failures_are_one_attempt() {
        let xml = r#"<testsuites><testsuite>
            <testcase classname="test_api" name="test_write"><failure message="assert 2 == 1"/></testcase>
            <testcase classname="test_api" name="test_write"><error message="failed on teardown with disk error"/></testcase>
            <testcase classname="test_api" name="test_close"><error message="failed on teardown with disk error"/></testcase>
        </testsuite></testsuites>"#;
        let result = profile(Runner::Pytest).parse(
            &[
                "test_api.py::test_write".into(),
                "test_api.py::test_close".into(),
            ],
            "",
            Some(xml),
            None,
        );
        assert_eq!(result.attempts.len(), 2);
        assert_eq!(result.attempts[0].outcome, Incomplete);
        assert_eq!(result.attempts[1].outcome, Failed);
        assert!(result.attempts[1].reason.contains("assert 2"));
        assert!(result.attempts.iter().all(|t| t.cleanup == Some(Failed)));
    }

    #[test]
    fn collision_and_duplicate_xml_records_do_not_pass() {
        let p = profile(Runner::Pytest);
        let row = r#"<testcase classname="path.test" name="read"/>"#;
        let xml = format!("<testsuite>{row}</testsuite>");
        let ids = ["path/test.py::read", "path.test.py::read"].map(String::from);
        let ambiguous = p.parse(&ids, "", Some(&xml), None);
        assert!(!ambiguous.issues.is_empty() && ambiguous.attempts.is_empty());
        let xml = format!("<testsuite>{row}{row}</testsuite>");
        let duplicate = p.parse(&ids[..1], "", Some(&xml), None);
        assert_eq!(duplicate.attempts[0].outcome, Unverified);
    }

    #[test]
    fn interrupted_pytest_preserves_failure_and_does_not_invent_starts() {
        let ids = [
            "test_api.py::test_fail",
            "test_api.py::test_hang",
            "test_api.py::test_pending",
        ]
        .map(String::from);
        let stdout = "collecting ... collected 3 items\n\ntest_api.py::test_fail FAILED [33%]\ntest_api.py::test_hang ";
        let result = profile(Runner::Pytest).parse(&ids, stdout, Some("<testsuites>"), None);
        assert!(!result.issues.is_empty());
        assert_eq!(result.attempts.len(), 2);
        assert_eq!(result.attempts[0].outcome, Failed);
        assert_eq!(result.attempts[1].outcome, Incomplete);
    }

    #[test]
    fn pytest_preserves_a_failed_call_while_teardown_is_pending() {
        let ids = ["tests/test_hang.py::test_fail".into()];
        let stdout =
            "collecting ... collected 1 item\n\ntests/test_hang.py::test_fail FAILED [100%]";
        let p = profile(Runner::Pytest);
        let pending = p.parse(&ids, stdout, None, None);
        assert_eq!(pending.attempts[0].outcome, Failed);
        assert_eq!(pending.attempts[0].cleanup, Some(Unverified));
        let stdout = format!("{stdout}\n{} ERROR [100%]", ids[0]);
        let error = p.parse(&ids, &stdout, None, None);
        assert_eq!(error.attempts.len(), 1);
        assert_eq!(error.attempts[0].outcome, Failed);
        assert_eq!(error.attempts[0].cleanup, Some(Failed));
    }

    #[test]
    fn libtest_keeps_failures_ignores_and_panic_diagnostics_apart() {
        let ids = ["fail", "panic_expected", "pass", "skip"].map(String::from);
        let stdout = r#"
running 4 tests
test fail ... FAILED
test panic_expected - should panic ... ok
test pass ... ok
test skip ... ignored, missing sdk

failures:

---- fail stdout ----
test pass ... FAILED
test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
"#;
        let p = profile(Runner::Cargo);
        let result = p.parse(&ids, stdout, None, None);
        assert_eq!(
            result
                .attempts
                .iter()
                .map(|a| a.outcome)
                .collect::<Vec<_>>(),
            [Failed, Passed, Passed, Skipped]
        );
        assert_eq!(result.attempts[3].reason, "missing sdk");
        assert!(
            p.parse(&ids, "Finished test profile", None, None)
                .attempts
                .is_empty()
        );
        let partial = p.parse(
            &ids,
            "running 4 tests\ntest fail ... FAILED\ntest pass ... ",
            None,
            None,
        );
        assert_eq!(partial.attempts[0].outcome, Failed);
        assert_eq!(partial.attempts[1].outcome, Incomplete);
        assert!(!partial.issues.is_empty());
    }

    #[test]
    fn playwright_keeps_retry_evidence_by_project_and_attempt() {
        let stdout = r#"{"suites":[{"title":"sample.spec.js","specs":[
          {"file":"sample.spec.js","title":"rename","tests":[
            {"projectName":"one","results":[
              {"status":"failed","duration":4,"retry":0,"error":{"message":"wrong name"},
               "attachments":[{"name":"trace","path":"/work/results/trace.zip"}]},
              {"status":"passed","duration":1,"retry":1}]},
            {"projectName":"two","results":[{"status":"passed","retry":0}]}]}]}]}"#;
        let ids = ["[one] › sample.spec.js › rename".into()];
        let events = r#"{"native_id":"[one] › sample.spec.js › rename","attempt":2,"step_id":"s","check_id":"name","actual":"Final","outcome":"passed"}"#;
        let mut p = profile(Runner::Playwright);
        p.retries = 1;
        let result = p.parse(&ids, stdout, None, Some(events));
        assert_eq!(result, p.parse(&ids, stdout, None, Some(events)));
        assert!(result.issues.is_empty(), "{result:?}");
        assert_eq!(result.unknown, ["[two] › sample.spec.js › rename"]);
        assert_eq!(result.attempts.len(), 2);
        assert_eq!(result.attempts[0].outcome, Failed);
        assert_eq!(result.attempts[0].attachments, ["trace"]);
        assert!(result.attempts[0].observations.is_empty());
        assert_eq!(result.attempts[1].attempt, 2);
        assert_eq!(result.attempts[1].outcome, Passed);
        assert_eq!(result.attempts[1].observations[0].actual, json!("Final"));
        assert!(!p.parse(&ids, "{}", None, None).issues.is_empty());
        assert!(p.parse(&[], "{}", None, None).attempts.is_empty());
    }

    #[test]
    fn unsupported_playwright_attachments_never_supply_paths_or_payloads() {
        let stdout = r#"{"suites":[{"title":"a.js","specs":[
          {"file":"a.js","title":"save","tests":[{"projectName":"","results":[
            {"status":"failed","retry":0,"attachments":[
              {"name":"trace","path":"../not-authorized"},
              {"name":"/private/path","body":"private-bytes"},
              {"path":"/output/screenshot-1-1.png"}
            ]}
          ]}]}]}]}"#;
        let result = profile(Runner::Playwright).parse(&["a.js › save".into()], stdout, None, None);
        assert_eq!(
            result.attempts[0].attachments,
            ["trace", "unnamed attachment", "unnamed attachment"]
        );
        let record = serde_json::to_string(&result).unwrap();
        assert!(!record.contains("private"));
        assert!(!record.contains("screenshot-1-1.png"));
        assert!(!record.contains("not-authorized"));
    }

    #[test]
    fn a_lone_passing_retry_cannot_clear_a_missing_first_result() {
        let stdout = r#"{"suites":[{"title":"sample.spec.js","specs":[
          {"file":"sample.spec.js","title":"rename","tests":[
            {"projectName":"","results":[{"status":"passed","retry":1}]}]}]}]}"#;
        let mut p = profile(Runner::Playwright);
        p.retries = 1;
        let result = p.parse(&["sample.spec.js › rename".into()], stdout, None, None);
        assert_eq!(result.attempts[0].attempt, 2);
        assert_eq!(result.attempts[0].outcome, Unverified);
        assert!(result.issues[0].contains("missing earlier result"));
    }

    #[test]
    fn interleaved_observations_retain_original_source_positions() {
        let events = r#"{"native_id":"b","step_id":"read","check_id":"id","actual":1,"outcome":"passed"}
{"native_id":"a","started":true}
{"native_id":"a","line":1,"step_id":"read","check_id":"forged","actual":2,"outcome":"passed"}
{"native_id":"a","step_id":"read","check_id":"id","actual":2,"outcome":"passed"}
{"native_id":"b","step_id":"done","check_id":"status","actual":3,"outcome":"passed"}"#;
        let parsed = profile(Runner::Cargo).parse(
            &["a".into(), "b".into()],
            "running 2 tests\ntest b ... ok\ntest a ... ok\n",
            None,
            Some(events),
        );
        assert_eq!(parsed.attempts[0].observations[0].line, 4);
        assert_eq!(parsed.attempts[1].observations[0].line, 1);
        assert_eq!(parsed.attempts[1].observations[1].line, 5);
        assert_eq!(
            parsed.issues,
            ["invalid observation at events.jsonl line 3"]
        );
    }

    #[test]
    fn captures_retain_their_position_within_each_native_attempt() {
        let events = r#"{"native_id":"save","step_id":"read","capture":"before","actual":42}
{"native_id":"save","step_id":"verify","check_id":"id","actual":42,"outcome":"passed"}
{"native_id":"save","step_id":"read","capture":"after","actual":42}
{"native_id":"save","attempt":2,"step_id":"read","capture":"after","actual":44}"#;
        let result = profile(Runner::Cargo).parse(&["save".into()], "", None, Some(events));
        assert_eq!(result.attempts[0].capture_offsets["read.before"], 0);
        assert_eq!(result.attempts[0].capture_offsets["read.after"], 1);
        assert_eq!(result.attempts[1].capture_offsets["read.after"], 0);
    }

    #[test]
    fn malformed_events_and_duplicate_captures_leave_valid_checks_intact() {
        let events = r#"{"native_id":"fail","started":true}
{"native_id":"fail","step_id":"start","capture":"id","actual":123}
{"native_id":"fail","step_id":"start","capture":"key","actual":"first"}
{"native_id":"fail","step_id":"start","capture":"key","actual":"second"}
{"native_id":"fail","step_id":"start","capture":"key","actual":"third"}
{"native_id":"fail","step_id":"s","check_id":"id","actual":null,"outcome":"failed","trials":8}
{"native_id":"fail","step_id":"s","check_id":"missing","outcome":"passed"}
{"native_id":"other","started":true}
{"native_id":"fail","step_id":"s","check_id":"unfinished""#;
        let result = profile(Runner::Cargo).parse(&["fail".into()], "", None, Some(events));
        let attempt = &result.attempts[0];
        assert_eq!(result.unknown, ["other"]);
        assert_eq!(attempt.outcome, Incomplete);
        assert_eq!(attempt.trials, 8);
        assert_eq!(attempt.observations.len(), 1);
        assert!(attempt.observations[0].actual.is_null());
        assert_eq!(attempt.observations[0].outcome, Failed);
        assert_eq!(attempt.captures["start.id"], json!(123));
        assert!(!attempt.captures.contains_key("start.key"));
        assert!(!attempt.capture_offsets.contains_key("start.key"));
        assert_eq!(result.issues.len(), 5);
    }
}
