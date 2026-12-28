# How much work can AirStrike run at once?

One Target can have up to **32 steps in flight** across its runs. Host slots,
resource claims, prerequisites and exclusive operations can reduce that number.
The [supervisor](../backend/server/src/dispatcher/supervisor.rs) shares those
slots among runs. Launching another Campaign on the same Target adds work to
the queue.

An **assignment** pairs a case with one configuration. A plan with 128 cases
and 16 applicable configurations per case has 2,048 assignments before
prerequisites. Two trials each bring it to 4,096 trials. On four eligible Hosts
with two slots each, at most eight independent jobs from that plan can run
together.

## Plan a large suite

- [Preview a Campaign](definitions.md#campaign-selection-and-limits). The
  [planner](../backend/core/src/planner/limits.rs) caps each launch at
  2,048 assignments, 4,096 trials, 8,192 steps,
  8,192 checks and 16,384 obligations. Compact JSON must fit within 4 MiB for
  the definition and 10 MiB for the plan.
- For a truncated preview, narrow dimensions with `when` and preview again.
  The planner rejects incomplete launches. A valid slice can still have
  unknown global totals. Keep the Target revision fixed across slices and
  count shared prerequisites once when computing combined coverage.
- Start with one slot per Host. Increase `parallelism` only after verifying
  isolation and measuring CPU, memory and service capacity. A machine with
  many cores can still have just one exclusive test account.
- Check evidence volume. A run has a [32 MiB inline observation
  budget](../backend/server/src/dispatcher/budget.rs). Overflow stops new
  admissions and the dispatcher attempts to preserve the receipt as an
  attachment. Split verbose runs before reaching the cutoff.

For example, a single case with 1,024 source values and 1,024 destination
values has 1,048,576 possible configurations. The full preview is truncated.
This launch selector produces just two jobs and a warning about global totals.

```json
{"when":{"source":["7"],"destination":["10","11"]}}
```

## Measure the core

```sh
cargo run --locked --release -p airstrike-core --example scale
```

The [benchmark](../backend/core/examples/scale.rs) uses distinct one-step
cases, each with one behavior and trial, on a single synthetic Host slot. It
admits one job, checks that two more scans respect the occupied slot and
supplies one synthetic receipt. All remaining jobs stay queued. The figures
cover in-memory operations only. Worker execution, database writes, network
transfers and model calls are outside the measurement.

Sample from commit `67a5103` on Linux x86-64, AMD Ryzen 9 3950X, Rust
1.99.1. Times are median milliseconds across seven samples after one warm-up
per size. The benchmark prints microseconds and compact JSON bytes.

| Cases | Preview | Create run | Admit one | Record one | Queued KiB |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 0.262 | 0.188 | 0.064 | 0.066 | 20.6 |
| 128 | 3.634 | 2.533 | 0.898 | 0.885 | 306.9 |
| 512 | 14.465 | 11.416 | 3.715 | 3.662 | 1,223.0 |
| 2,048 | 75.633 | 67.202 | 23.899 | 24.182 | 4,887.5 |

At 2,048 cases, the first busy scan took 25.45 ms and the unchanged scan
took 1.95 ms. The first scan records the waiting reasons and
[recomputes the assessment](../backend/core/src/execution/lifecycle.rs).
Peak resident memory across the entire benchmark process was 46.9 MiB.
These measurements characterize this fixture and machine. A real throughput
test must also run the workers and persist their evidence.

## What would prove the concurrency goal?

For example, to demonstrate two million simultaneous tests, show two million
distinct cases with worker-confirmed execution overlapping the same interval
in one Target. Publish the workload, interval, hardware and trace of starts
and finishes. Report configuration variants, queued work and retries
separately. Show that no worker exceeded its grants and that every accepted
check can be reconciled to its evidence after a worker interruption.

Reaching that goal requires changes to the current engine. Partition frozen
plans into bounded batches with stable check identities. Schedule independent
batches against shared, fenced resource claims. Update affected verdicts as
receipts arrive, verify them against offline replay and page the results. Test
each increase in concurrency against completion latency, memory consumption
and recovery correctness before raising limits.
