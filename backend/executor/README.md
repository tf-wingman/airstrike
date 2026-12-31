# Test campaigns

The server calls `execute` after a user starts a run or a user-enabled schedule fires. It supplies the frozen selection, builds, revisions, limits and allowed targets. Each selected case variant gets one result per applicable target. An empty selection runs nothing.

## Dispatch

1. Group selected variants by target and [runner profile](../runner/README.md). Resolve each case revision and variant to one native test ID. Keep gaps visible.
2. Wait for each selected prerequisite on the same target. A missing, circular or failed prerequisite blocks its dependents. Other work can continue.
3. Collect native tests in the [Linux sandbox](../sandbox/README.md). Check permissions again before running the exact selected IDs. An [SSH target](../remote/README.md) needs a server-approved route.
4. Record process status, individual attempts, check observations and cleanup separately. Send progress to the server and return all results to the [report renderer](../report/README.md).

The parallel limit counts active commands. Wall time includes pauses. Runner time adds the time of each concurrent command, including collection. Each output stream or file has its own byte limit.

A target with `runners = []` accepts manual observations without a worker or SSH route. Native assignments on that target stay blocked. A manual case needs `manual_by` on each check and no native binding.

## Shared setup

For example, select profiles `prepare` and `read`. Give both the local resource `data`. Set `depends_on` to `["prepare"]` for `read`. The target must allow that resource.

- The executor gives one profile at a time access to `/resource/data`. This private directory survives collection and execution. It is removed after the last consumer.
- If ownership or cleanup is uncertain, the executor holds conflicting work for review. It leaves an unknown directory intact.
- Only the local target supports named directories across commands. The runner owns ordinary fixtures. The sandbox cannot operate host devices or privileged services.

## Run controls

| Action | Result |
| --- | --- |
| Pause and resume | Let active commands finish. Wait before starting the next command. |
| Stop | Cancel active commands and skip pending work. Wait for cleanup. |
| Recover | Read stored receipts and continue pending work. Hold an interrupted dispatch with no receipt for review. |
| Retry | Append attempts within the original limits. Recreate selected prerequisites that supplied a shared directory. Keep unrelated passes and the first failure. |

For a test with automated and manual checks, record a pending review on the
original attempt when the automated checks pass. A missing review does not
prevent retrying a failed or unstarted test. Each retry needs its own evidence.

Start a new run after any change to the frozen inputs. A completed campaign can still contain failed, blocked or unverified work.

On a normal server shutdown, the executor stops assigning work and gets up to
five seconds to save active commands. After restart, select **Recover** to
continue. A command without a saved receipt stays on hold for inspection.

## Evidence

Use `AIRSTRIKE_EVENTS` to record observations at the specified step. A native pass alone cannot confirm a required check.

Event times show when the controller received or parsed evidence. Within each invocation, the log preserves the original order of observations in `events.jsonl`. Each parsed observation links to that file and names the source line.

- A `$output` reference needs an earlier capture in the same attempt.
- The server resolves each [pinned rule](../cases/README.md) to a literal before dispatch. An unresolved `$rule` cannot supply a pass.
- Record manual checks through `observe` against the exact revision, target and attempt.

The run's ignored output directory contains a private `.executor` checkpoint and one `invocation-N` directory per command. Keep these files out of Git. Use `read_checkpoint` to restore a saved result. Use `reinterpret` with verified original files to apply a parser correction. Neither operation starts a runner.

[Playwright failure screenshots](../runner/README.md#playwright-failure-screenshots) require explicit opt-in. The executor retains a validated PNG only for its selected native ID and failed attempt. Use synthetic pages without sensitive data. A missing screenshot leaves the native verdict intact. The executor never follows attachment paths from a reporter.

## Verification

Run `cargo test -p airstrike-executor` for unit tests. On a prepared Linux worker with system Chromium, run `cargo test -p airstrike-executor --test native -- --ignored` for isolated pytest, Cargo and Playwright Test campaigns with disposable fixtures.
