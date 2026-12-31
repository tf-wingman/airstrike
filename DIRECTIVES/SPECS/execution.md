# Test execution, parsing and reports

**A test result needs evidence.** The [campaign executor](executor.md) records what happened. A deterministic parser compares that record with the selected tests. A deterministic renderer produces the report and chronological log. Agents prepare the product templates before the run and can explain gaps afterward.

Only a user action or a user-enabled [cron schedule](workflow.md) starts a run. Test execution, result parsing and reporting then proceed together. An agent can assist with interpretation independently.

## Before execution

During test design or implementation, the assigned agent prepares the product's Markdown and HTML templates. Use the product assessment to choose useful groupings, labels and units. For example, a package report can group by platform and build. An API report can group by operation and role.

The agent uses the runner's output format and test IDs to map results to the templates. Save the templates and **run profile** in the product test repository. Reuse them across runs and update them when the product's reporting needs change.

| Part | Required contents |
| --- | --- |
| Runner | Supported implementation method, command, environment, prerequisites, collection rules, limits and cleanup |
| Mapping | Native IDs, parameters and result fields that identify the case revision, variant and checks |
| Parser | Input format and version, supported parser, rules for attempts, status, evidence, missing output and process errors |
| Report templates | Markdown and HTML layouts for the summary and detailed report. Define grouping, columns, units, links and missing-value labels. |
| Log template | Time, run, worker, attempt, case, step, event, source sequence and evidence reference |

Reuse existing parsers and adapt existing templates where possible. If a parser is missing, an agent can propose one with representative input and expected output. Do not load arbitrary product code into the backend. A new AirStrike parser needs a development change. A report template cannot decide an outcome.

Before collection and again before execution, the backend must verify the adapter, command, target, permitted resources and limits against the assignment. A profile cannot grant permission to run a command. Apply the same isolation to collection as to execution.

Before enabling a profile, compare parsed records with known samples. Include a pass, an intended assertion failure, a skipped test, an empty selection, a repeated attempt and interrupted or malformed output. Reject a mapping that assigns a result to the wrong case.

## Use the product's native runner

Support pytest, `cargo test` and Playwright Test through the same executor. Choose the runner that fits the suite. A product can use several. Add another adapter when a product needs one.

| Runner | Example source of test results | Keep distinct |
| --- | --- | --- |
| pytest | JUnit XML | Parameterized cases and setup, test or teardown errors |
| `cargo test` | Named results from the Rust test harness | Test binary, test name and build diagnostics |
| Playwright Test | JSON reporter | Browser project, test, retry and attachments |

Use the output supported by the selected runner version. Cargo's `--message-format=json` controls diagnostic messages. Do not infer test verdicts from a successful build.

- https://docs.pytest.org/en/stable/how-to/output.html
- https://doc.rust-lang.org/cargo/commands/cargo-test.html
- https://doc.rust-lang.org/rustc/tests/index.html
- https://playwright.dev/docs/test-reporters

## Execution contract

1. Freeze the plan, selected variants, target build, test revision, fixtures, runner, parser and templates. Check the required capabilities. Keep the reason for every omission.
2. Collect native test IDs for automation. List manual checks separately. Compare them with the intended selection. Resolve collisions and report missing IDs. An empty selection has no passing tests.
3. Run only the authorized selection. Isolate resources. Record start, completion, timeout, cancellation, process status and cleanup independently. Keep the first failure.
4. Capture output and files for each attempt. Prevent credentials from entering captured evidence. Save raw files and logs in the product's local output directory. Never commit run output to Git. See [Storage](storage.md).
5. Parse the recorded output. Join by native test identity and parameters. Verify required checks at the specified steps. Retain unknown IDs separately. Never assign results by row position.
6. Save the summary, evidence references and report in PostgreSQL. Write the summary and report to the product's test workspace as well. A retry adds an attempt. It cannot overwrite the first attempt.

For a manual check, record the signed-in observer, action, actual observation, time and evidence against the exact run, case revision, variant, attempt and check. Apply the specified comparison. Keep a required human judgment explicit. An unanswered request for judgment remains unverified.

An exit code is a process observation. A test of a refusal can require a nonzero exit code and a specific diagnostic. A successful process can still have zero assertions.

## Outcomes

| Outcome | Evidence rule |
| --- | --- |
| Passed | At least one required behavior check ran. All required checks matched, including required cleanup. |
| Failed | An observed result violated a specified check. Keep this evidence even if a later step aborts. |
| Blocked | A selected case could not start because a prerequisite was unavailable. |
| Skipped | A deliberate exclusion or a runner skip prevented execution. Record who or what skipped it and why. |
| Incomplete | Execution started but stopped before the required observations finished. |
| Unverified | Output is missing, ambiguous, unsupported or cannot be bound to the required observation. |

Keep the cause separate from the outcome. A failed fixture does not prove a product defect. If a later run passes, show both results. Never present an unverified, skipped, incomplete or blocked requirement as satisfied.

A missing binding, unresolved expectation or empty set of behavior checks leaves a gap. Preserve completed checks from partial drafts.

## Assertion evidence

The runner evaluates assertions. AirStrike keeps the native result and links available observations to the case description. A test writer can record a specific observation when the product needs that evidence. Avoid universal assertion interception.

For example, a test can check both an HTTP refusal and the saved document name. If the output shows only a test pass, report that pass at the native test level. If the output identifies only the HTTP check, the saved name is still unverified. Do not count either result as proof that both checks ran.

Keep a failed assertion visible even if teardown times out. Show the failed check and the unfinished cleanup separately. An interruption before any verdict leaves the started test incomplete.

## Report and log

The deterministic renderer fills the saved templates from one set of parsed results. Use the versions recorded for the run. Markdown and HTML show the same counts, outcomes and gaps. No model is needed to produce either format.

For each run, write `summary.md`, `summary.html`, `report.md` and `report.html` in its Git-ignored output directory. Link the summary to the detailed report. For an interrupted run, show what finished and what remains unknown. Regenerate missing files from saved results and templates without executing tests again.

- **Summary.** Identify the target, revisions, scope, trigger and review status. Show required gaps first. Count case IDs, variants, generated trials and attempts separately.
- **Coverage.** Show the numbers discovered, collected, selected, started, checked and completed. Identify which checks lack evidence. Give the denominator for each percentage.
- **Detail.** For each discrepancy, show the expected value, actual observation, checkpoint, first failing attempt, later attempts and cleanup. Link to the raw evidence and case revision.
- **Log.** Preserve each source's event order. Label interleaved events with their source and time. Do not infer causation from timestamps alone.
- **Release evidence.** Start with every required obligation in the frozen release plan. Match each one to the exact accepted design, bindings, variant, checks and release build. Show missing or failed evidence even if a filter, suite edit or cost limit removed the case from the run. A report does not authorize a release.

## When a parser cannot decide

Keep the raw evidence and the unresolved fields. An agent may add an explanation with evidence links and a proposed reason. Label it as an interpretation. It cannot set a verdict, edit a log or change an expected value.

A parser correction needs a new profile or parser revision and a sample that exposes the error. Parse the same saved evidence again. Store the new interpretation alongside the original. Do not repeat product actions just to reinterpret output.
