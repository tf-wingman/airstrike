# AirStrike Test Executor

## Purpose and scope

The AirStrike Test Executor coordinates a complete test campaign across one or more targets and test frameworks. It tracks the selected work, the outcome of each case and any resources that still need attention.

A **campaign** is a selection of tests, variants and targets. A **run** is one execution of that selection. The executor starts work on a user request or a user-enabled cron schedule. Its responsibility ends when it has accounted for the selected work, reported any unresolved cleanup and handed the evidence to the reporting tools.

## Architecture

```text
               Run now or cron
                      ↓
┌───────── AirStrike Test Executor ─────────┐
│     Campaign coordination and progress    ├──→ Evidence → Reports
│                     ↕                     │
│   Target worker and resource management   │
│                     ↕                     │
│               Runner adapter              │
└───────────────────────────────────────────┘
       Selected tests ↓ ↑ Native results
    pytest · cargo test · Playwright Test
```

The diagram shows one assignment. A campaign can combine many. For example, the same build can have Rust library tests, Python API tests and browser journeys. Each uses its own runner. The executor combines their progress, outcomes and remaining gaps into one run.

| Part | Responsibility |
| --- | --- |
| Campaign coordination | Keep the selection and build fixed, order dependent work, assign targets and account for each selected variant. |
| Target worker | Supervise runner processes, enforce time limits, manage assigned resources and collect results. |
| Runner adapter | Translate selected variants into native test selections. Associate reported results with the correct cases, variants and attempts. |
| Native runner | Discover and execute tests, manage ordinary fixtures, evaluate assertions and produce native results. |

## Boundaries

- **Before the run**, agents assess the product, design cases and prepare tests and report templates. The executor uses the selected revisions. It cannot change expectations or expand the authorized scope.
- **During the run**, the AirStrike worker supervises the runner from outside the test process. The executor owns campaign resources and recovery. The runner controls individual test steps, fixtures and assertions. A native pass establishes only what the available evidence supports.
- **After execution**, the [parser and renderer](execution.md) use the recorded evidence to produce the summary and detailed report. The executor has no authority to accept a design or approve a release.

These are responsibilities within one system. They require no separate services. The chat Coordinator cannot start a run.

## Plan and dispatch

1. Use the [run profile](execution.md) to fix the selected cases, variants, targets, builds, fixtures, limits and versions. Include required setup and restoration. If a prerequisite is outside the allowed scope, report the affected work as blocked.
2. Order prerequisites before their dependents. Report missing or circular dependencies. A failed prerequisite blocks dependent work. Continue independent work where resources permit.
3. Run independent assignments in parallel within the budget. Give an exclusive resource to one owner at a time. Keep related tests together when their native runner shares setup.
4. Start the selected runner under supervision. A single invocation can execute many cases. Use a separate invocation when isolation or ordering requires it. Account for the runner's own parallelism and retries.
5. Record progress by target and test identity where available. Keep the planned selection visible when a runner stops early. Combine results from all targets, including missing and partial results.

## Resource ownership

Leave ordinary fixtures and their cleanup with the native runner. The test writer identifies resources that can survive a runner crash and need external recovery. Examples include a mounted volume, a temporary account and a service process.

For each such resource, identify the owner, lifetime, exact resource and safe release action. The worker records its recovery information as the resource is acquired. The executor can provide a resource to the test or use a reference supplied by the test. Product-specific cleanup belongs with the product's tests.

- Release a shared resource after its last consumer. Restore previous state when the assignment requires it.
- On failure, timeout or cancellation, stop the affected work before releasing resources it could still use. Attempt cleanup even after the runner exits unexpectedly.
- If ownership or release is uncertain, preserve the evidence and block conflicting work. Never guess which resource to remove. Continue work on unaffected resources.
- Record the test outcome and cleanup outcome separately. A failed assertion remains a failure if cleanup also fails. An otherwise successful test with unconfirmed required cleanup cannot pass.

## Interruption and recovery

A pause stops new dispatch. Let active runner invocations finish and allow cleanup. Resume from the remaining assignments. A stop cancels pending work, stops active invocations and preserves restoration work.

After a worker or host restarts, keep completed results. Determine which processes and resources remain before continuing. Distinguish tests that failed, tests that started without finishing and tests that never started. If progress is unknown, report that uncertainty.

Collect missing output from the original attempt when possible. A retry creates a new attempt after conflicts are resolved. Do not repeat a product action solely to rebuild a report. Use a new run if the build or tests change.

## Example

A test starts a temporary service and checks a document update. The runner records a wrong saved name and then crashes before teardown. The worker retains the assertion failure and uses the recorded service identity to stop the service. If it cannot confirm the stop, show the cleanup issue separately and hold work that needs the same port.
