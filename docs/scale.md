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

[Cartesian products](matrix.md) store domains, column defaults and edited
coordinates. Three dimensions with 100 values each have a million rows.
With coverage off by default, ticking the last row adds one override.
The planner can visit required exceptions directly. A required default
can request work across the whole domain. Always preview it first.

Each table supports 16,384 columns and up to 16,384 override coordinates
or handpicked rows, subject to the definition byte limit. That row limit
does not cap the generated Cartesian product. Each reader page covers up to
512 rows, 16,384 cells and 4 MiB. Use fewer columns or rows for long
expectations. Narrow the filters if an exact count exceeds the safe integer
range of the web client. A complex union of support profiles and exclusions
can exhaust the index work budget even for a small page.

A Target can have up to 4,096 tables. Identical configurations across tables count once in a
numbered slice. A row with no required cells can occupy a position
without creating a job.

- [Preview a Campaign](definitions.md#campaign-selection-and-limits). The
  [planner](../backend/core/src/planner/limits.rs) caps each launch at
  2,048 assignments, 4,096 trials, 8,192 steps,
  8,192 assertions and 16,384 obligations. Compact JSON must fit within 4 MiB for
  the definition and 10 MiB for the plan.
- For a truncated preview, filter parameters with `when`, select a numbered
  slice or reduce the number of cases. The planner rejects incomplete
  launches. A valid plan can still have unknown global coverage totals.
- Start with one slot per Host. Increase `parallelism` only after verifying
  isolation and measuring CPU, memory and service capacity. A machine with
  many cores can still have just one exclusive test account.
- Check evidence volume. A run has a [32 MiB inline observation
  budget](../backend/server/src/dispatcher/budget.rs). Overflow stops new
  admissions and the dispatcher attempts to preserve the receipt as an
  attachment. Split verbose runs before reaching the cutoff.

With no named matrices, a single case with 1,024 source values and 1,024 destination
values has 1,048,576 possible configurations. The full preview is truncated.
This launch selector produces just two jobs and a warning about global totals.

```json
{"when":{"source":["7"],"destination":["10","11"]}}
```

## Review one configuration slice

To preview the last 64 configurations of that same million-row grid, use
the following selector. Slice numbers start at 1.

```json
{"slice":{"number":16384,"rows":64}}
```

The [planner](../backend/core/src/planner/configurations.rs) jumps straight
to row 1,048,513. The returned `configuration_range` includes `first`,
`last`, `total` and `slices`. The final row is 1,048,576. Only this slice
can start with the previewed digest. An [HTTP integration test](../backend/server/tests/api/runs.rs)
selects the last row alone, rejects the same digest with a different
slice and replays the resulting single job. The JSON report preserves
`run.scope.slice` and the top-level `configuration_range` so downstream
tools can distinguish a partial result from a whole-grid run. Text and
HTML reports show the selected rows in the plan warnings.

- Campaign, Host and parameter filters apply first. Parameters are ordered
  by key. Values retain their declared order. The last parameter changes
  fastest. Keep filters, Host, policy, slice size and Target revision fixed
  when stepping through a series.
- Choose 1 to 16,384 rows per slice. The planner can address up to
  4,294,967,295 slices per selection. Narrow very large grids first.
  One row can produce several jobs, no jobs or enough work to exceed a plan
  limit by itself. Exclusions and missing coverage stay visible.
- **Pairwise** requires a single view of the interactions being sampled.
  Use a smaller Campaign with that policy. Exhaustive, boundary, risk,
  change and regression selections can be sliced.
- Each launch records a separate run. Assertion and obligation keys stay
  stable across slices of the same definition. Prerequisites stay with
  their configuration. A single-job rerun keeps only that job and its
  prerequisites. Review repeated assertions separately when combining results.

These row counts measure the filtered grid before exclusions. Use
the actual per-Run counts for evaluated coverage. A single slice never
establishes a verdict for other slices.

## Measure the core

```sh
cargo run --locked --release -p airstrike-core --example scale
```

The [benchmark](../backend/core/examples/scale.rs) uses distinct one-step
cases on a single synthetic Host slot. Each case has one expected behavior
and one trial. The benchmark admits one job, checks that two more scans
respect the occupied slot and supplies one synthetic receipt. All remaining
jobs stay queued. The figures cover in-memory operations only. Worker
execution, database writes, network transfers and model calls are outside
the measurement.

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

## Measure a complete run

Use the [Linux prerequisites](start.md#start-from-source) except Node.js and
npm. On a running PostgreSQL server, provision an empty `airstrike_benchmark`
database with the [same roles and grants](../backend/db/README.md) as AirStrike.
Use `PGHOST`, `PGPORT` and `PGUSER` to select the server and database owner.
Defaults are `127.0.0.1`, `5432` and `airstrike_owner`. Use a PostgreSQL
password file if required. Choose a `TMPDIR` outside Git.

```sh
scripts/benchmark.sh 256
```

The [script](../scripts/benchmark.sh) builds release binaries from the checkout,
starts a loopback HTTP server and stops it on exit. Benchmark data stays in
the benchmark database. Use an empty database for each measurement.
The argument selects the largest run in the sequence below
and defaults to 128. Each CLI call has a 180-second timeout.

One Target uses a single local Host with eight slots. Each distinct case has
one trial, one Echo step with zero requested delay and one stdout assertion.
Every row requires a passing run, one receipt per job and an identical
assessment on replay. Build, setup, import, preview and replay are untimed.

Each server and CLI build ran the sequence once on the same Linux x86-64
machine with an AMD Ryzen 9 3950X, Rust 1.99.1 and PostgreSQL 18.7. Each
build used a fresh database with default durability settings.

| Cases | Commit | Run ms | CLI ms | Cases/s | Worker ms | Revisions | History MiB | WAL MiB |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | `bd12688` | 637 | 1,039 | 12.56 | 8 | 17 | 0.07 | 0.44 |
| 8 | `487ffd5` | 313 | 1,047 | 25.56 | 6 | 4 | 0.01 | 0.22 |
| 64 | `bd12688` | 6,654 | 7,085 | 9.62 | 49 | 130 | 3.42 | 13.83 |
| 64 | `487ffd5` | 3,131 | 4,100 | 20.44 | 43 | 25 | 0.16 | 3.07 |
| 128 | `bd12688` | 14,181 | 15,140 | 9.03 | 125 | 258 | 13.13 | 50.17 |
| 128 | `487ffd5` | 6,533 | 7,140 | 19.59 | 122 | 49 | 0.38 | 8.98 |
| 256 | `bd12688` | 41,667 | 42,294 | 6.14 | 251 | 514 | 51.36 | 191.21 |
| 256 | `487ffd5` | 12,836 | 13,204 | 19.94 | 243 | 97 | 1.04 | 30.16 |

- **Run** spans creation through finish and supplies the cases/s denominator.
  **CLI** spans launch through result download, including one-second polling.
  **Worker** sums reported step durations, which can overlap.
- **History** sums `pg_column_size(snapshot)` across stored revision rows,
  including checkpoints and deltas. It excludes indexes and row overhead.
  **WAL** measures server-wide write-ahead log growth during the CLI interval,
  including writes to other databases. Neither figure measures disk I/O.

At 256 cases the baseline wrote 514 full snapshots. In `487ffd5` the
[dispatcher](../backend/server/src/dispatcher/supervisor.rs) grouped admissions
and ready receipts into fewer updates. [PostgreSQL](../backend/db/migrations/0015_run_checkpoints.sql)
stored a full checkpoint at least every 16 revisions and at completion,
using smaller deltas where possible. The live [run](../backend/storage/src/run.rs)
still updates in full.

These samples compare entire builds. CLI polling also narrowed to one run.
Repeat measurements under comparable load. Receipt timing affects batch
sizes, and filesystem latency affects both PostgreSQL commits and
[worker journal](../backend/workers/src/journal.rs) syncs.

## What would prove the concurrency goal?

For example, to demonstrate two million simultaneous tests, show two million
distinct cases with worker-confirmed execution overlapping the same interval
in one Target. Publish the workload, interval, hardware and trace of starts
and finishes. Report configurations, queued work and retries
separately. Show that no worker exceeded its grants and that every accepted
assertion can be reconciled to its evidence after a worker interruption.

Reaching that goal requires changes to the current engine. Partition frozen
plans into bounded batches with stable assertion IDs. Schedule independent
batches against shared, fenced resource claims. Update affected verdicts as
receipts arrive, verify them against offline replay and page the results. Test
each increase in concurrency against completion latency, memory consumption
and recovery correctness before raising limits.
