# AirStrike CLI and native Rust SDK

The `airstrike` binary and `airstrike_sdk::Client` use the same typed API
as the desktop and terminal clients. They work with a running AirStrike
server. They do not open a database connection or execute tests locally.

## Install and connect

From the repository root, use the stable Rust toolchain.

```sh
cargo install --locked --path clients/rust-sdk --bin airstrike
airstrike --help
```

For [shared access](../../backend/server/README.md#open-a-workspace-without-sign-in),
leave both token variables unset. The CLI and `Client::from_env()` then connect
without credentials. Rust callers can also use `Client::open(url)` explicitly.

For sign-in, set `AIRSTRIKE_TOKEN_FILE` to the private token file created beside the
server's configuration at initialization, or set `AIRSTRIKE_TOKEN` from a
secret manager. Supply exactly one. The file must contain one token and
may end with a newline. On Unix give it mode 0600 or 0400. The CLI has no
token flag. Keep tokens, exported Target data and logs outside Git.

```sh
airstrike me
airstrike targets
```

The default endpoint is http://127.0.0.1:8484. Set `AIRSTRIKE_URL` or use
`--url` to select another server, including a reverse proxy path if needed.
The client supplies the API version. Use HTTPS outside loopback. The client
rejects redirects, embedded credentials, query strings and fragments in
the configured base URL.

## Onboard a Target

For a two-minute walkthrough using the local Echo worker, follow
`examples/README.md`. The sample needs no model or external application.

- `airstrike create NAME --source SOURCE --source-revision REF` creates an
  independent Target. Creation requires an administrator. A source label
  describes the project. Operators separately authorize source and Host access.
- `airstrike target TARGET` returns metadata, the current revision and the
  working definition. `airstrike bindings TARGET` lists available Host
  profiles. `airstrike probe TARGET HOST` asks the server to verify a Host.
- `airstrike definition TARGET` exports the definition. Use
  `airstrike revisions TARGET` and `airstrike definition TARGET --revision N`
  to inspect an earlier version.
- `airstrike import TARGET FILE --revision N --reason TEXT` replaces the
  **entire working definition**. Pass the revision you edited. An omitted
  collection becomes empty. With `--keep-agents`, Agents from that revision
  keep their settings and new Agent keys from the input are appended.
- `airstrike update TARGET FILE` accepts a complete `UpdateTarget` record
  with `revision`, `name`, `description`, `source`, `source_revision` and
  `archived`. A saved run keeps its frozen definition.

Use UUIDs for Targets, runs, jobs, attempts, artifacts, incidents and
principals. Hosts, Campaigns, Test Cases, Expected Behaviors and Agents
have Target-local keys. File inputs accept `-` for stdin. JSON files must
contain one object. Each object must have unique keys after JSON escape
sequences are decoded, including nested filters and Host Capabilities
stored in `labels`.

## Inspect Spec Matrices

Use `airstrike matrix TARGET` to list the named tables in the working
revision. Each summary counts Configurations and distinguishes required, unticked,
inapplicable and undecided cells. A Target with only legacy declarations
returns an empty list. Use `airstrike matrix TARGET show KEY` for the saved
declaration. The `dimensions` array names the Parameters. A Cartesian matrix
stores a `product` with defaults and exceptions. A handpicked table stores
`variants`. Use `page` to see the resolved decisions and expectations in either.

```sh
airstrike matrix "$target" page documents --revision "$revision" \
  --offset 0 --limit 32 --when role=viewer --column action:save
airstrike matrix "$target" diff --from 2 --to 3 --offset 0 --limit 64
```

Page offsets start at zero after filtering. `totals` covers all rows matching
the query and the requested columns. `matrix_totals` covers the complete
matrix when exactly representable. Diff offsets count changes between the
two revisions. Continue with the returned `next_offset`.
See the [runnable example](../../docs/matrix.md#try-it-locally).

Add `--run RUN` to `show` for the frozen matrix and its evidence. Each result
identifies a column and exact configuration with a status, light, counts and
links to contributing Test Cases, jobs, Assertions and obligations. A cell outside
the plan has no result. Check `truncated` before interpreting coverage.

### Edit a working matrix

Use the revision from the table you reviewed. For example, in a matrix
named `editing`, require the Save Operation for all viewer Configurations. Preview the
number of changed and inapplicable cells with `--dry-run`. Omit that flag to
save against the same revision.

```sh
airstrike matrix "$target" tick editing --revision "$revision" \
  --when role=viewer --column action:save --reason "Verify refusal" --dry-run
```

Use `untick` with the same selectors to remove a requirement. Repeated
`--when` values for one Parameter are alternatives. Filters for different
Parameters must all match. Pass `--column action:KEY` for an Operation or
`--column behavior:KEY` for an Expected Behavior. Repeat `--column` to
select several keys. To change a whole column, supply `--all-rows`. For a whole
row, specify `--all-columns`. Inapplicable cells retain their status.

`airstrike matrix TARGET generate KEY --revision N --reason TEXT` converts a
handpicked list to a Cartesian product. Existing products keep their defaults.
If the matrix declares `profiles`, each row must match at least one whole profile.
Overlapping profiles produce a single row. Shared invalid combinations are
always skipped. Existing rows keep their decisions. New cells
start undecided unless you supply `--fill required` or `--fill off`.
Use `--dry-run` to preview the counts. `added_variants` counts new combinations.
`changed_cells` counts decisions in those new combinations, so it is zero
when the new cells are undecided.

Rust clients can call `Client::matrix_page`, `Client::preview_product`,
`Client::product_cases` and `Client::save_matrix_cells`. For a local
definition, use `MatrixPageRequest::read`, `generate_product` and
`matrix_changes` from `airstrike_model`.
Send an entire coordinate with each cell edit. Whole-column updates can
change a product default, including how future rows start. Filtered edits
write exceptions for the selected coordinates.

## Launch and inspect

With the example imported and `target` set to its UUID, the following
commands preview the viewer Campaign on the local Host, limited to ticks
in the Editing matrix. Without `--matrix KEY`, every named matrix contributes
its ticks. Review the selection, blocked work, omissions and warnings before
starting.

```sh
work=$(mktemp -d)
airstrike preview "$target" --matrix editing --campaign viewer --host local > "$work/plan.json"
jq '{scope, assignments, warnings, truncated}' "$work/plan.json"
```

```sh
airstrike start "$target" --plan "$work/plan.json" > "$work/start.json"
run=$(jq -er .id "$work/start.json")
airstrike logs "$target" "$run" --follow
airstrike run "$target" "$run" --check > "$work/result.json"
airstrike report "$target" "$run" --format html --output "$work/report.html"
airstrike replay "$target" "$run"
```

- `start --plan` uses the saved Target, scope and digest. You can also pass
  `--digest DIGEST` with the same selectors used for `preview`. Repeat
  `--case` for Test Cases, `--behavior` for Expected Behaviors or
  `--when PARAMETER=VALUE` for additional Parameter values.
  `--policy` and `--seed` select the coverage policy and seed.
- `runs TARGET` lists all summaries, newest first. For a page, add
  `--limit 50` (1 to 200). Use the last ID from that page as `--before RUN`
  to fetch older runs. With only `--before`, the page size defaults to 50.
  Use `runs TARGET --open` without pagination to see open runs across all
  pages.
- `run TARGET RUN` returns the full snapshot.
  `--wait` polls that run's summary until a terminal state, then fetches
  the snapshot. `--check` also waits, writes the
  snapshot and exits 5 unless the state is `finished`, the verdict is
  `pass` and no current Assertion has a provisional Judge decision. Inspect
  `assessment.checks` where `provisional` is true. To accept those decisions
  for this invocation, use `--check --allow-provisional`. The warning stays on
  stderr and stdout retains the original JSON. Failures still exit 5.
  A stopped run can resume and remains nonterminal.
- `control TARGET RUN COMMAND --revision N [--job JOB]` targets the whole
  run unless you supply a Job. Use the run revision. Commands are `start`,
  `stop`, `resume`, `abort`, `retry` and `rerun`. Inspect the returned run
  ID because a retry or rerun may create a linked run.
- `logs TARGET RUN` accepts `--job` and `--attempt`. `events TARGET` follows
  activity across that Target. Both commands return one JSON page with
  `entries`, `next` and `more`. Resume with `--after NEXT` using identical
  filters. `--follow` emits JSON Lines when piped. Logs drain after the run
  terminates. Event following continues until interrupted.
- `report` accepts `text`, `json` and `html` and defaults to text on stdout.
  `artifact TARGET RUN ARTIFACT --output FILE` saves binary evidence.
  Explicit export paths must be new files in an existing directory.
  `replay` recomputes decisions from recorded evidence.

### Run one configuration slice

Supply both `--slice NUMBER` and `--slice-rows ROWS` on a manual preview.
Numbering starts at 1. A slice contains up to 16384 configuration rows.
AirStrike applies Campaign, Host and Parameter filters before numbering
rows. Pairwise coverage requires the entire grid. If the Campaign uses
pairwise, select another policy explicitly or omit both slice options.

```sh
airstrike preview "$target" --slice 2 --slice-rows 100 > "$work/slice.json"
jq '{configuration_range, warnings, truncated}' "$work/slice.json"
```

Inspect `configuration_range` for the inclusive `first` and `last` rows,
the filtered `total` before exclusions and the number of `slices`. Coverage
counts apply only to this slice. Reduce the row count if the plan is
truncated. To reach just the last row of a 1,048,576-row grid, use
`--slice 1048576 --slice-rows 1`.

After review, use `airstrike start "$target" --plan "$work/slice.json"`
without any selectors. With `start --digest`, repeat both slice options
and every other selector exactly as previewed.

## Judge calibration

Anyone with read access can use `airstrike calibration TARGET RUN` on a
terminal run to compare provisional Judge decisions with human references.
It returns counts by Expected Behavior and Judge configuration, with the
latest reference for each reviewed Assertion in each trial. The comparisons
describe the reviewed sample.
Calibration never qualifies a Judge, changes a verdict, relaxes `--check`
or calls a model.

Use `airstrike calibration TARGET RUN history KEY TRIAL_ID` for the latest
100 references, newest first. Copy `key` and `trial_id` from the same
`assessment.checks` entry in `airstrike run TARGET RUN`. Trials can share
an Assertion key.

Operators and owners of an active Target can append a human reference.
Review an Assertion with an attempt ID and a provisional `pass`, `fail` or
`inconclusive` verdict. This command prints a separate blank JSON form
for each eligible decision.

```sh
airstrike run "$target" "$run" | jq '
  .assessment | .digest as $digest | .checks[]
  | select(.provisional and .attempt_id)
  | select(.verdict == "pass" or .verdict == "fail" or .verdict == "inconclusive")
  | {assessment_digest: $digest, key, trial_id, attempt_id,
     verdict: null, reason: "", previous_id: null}'
```

Save one form outside Git. Set `verdict` to your own `pass`, `fail` or
`inconclusive` decision and give a nonempty `reason` of up to 1024 UTF-8
bytes. For a correction, set `previous_id` to the latest reference ID you
reviewed. Keep it null on the first submission.

Submit with `airstrike calibration TARGET RUN record FILE` or use `-` for
stdin. A conflict means you should review the current evidence and history
before submitting again. Use `--request-key` to replay the same request
only if delivery was uncertain.

## Agents, access and incidents

`models TARGET` reports provider capabilities. `messages TARGET --agent KEY`
reads chat history. `message TARGET FILE` submits a UTF-8 request to the
Coordinator by default. It returns an acknowledgment. `interrupt TARGET KEY`
requests interruption of the Agent's current turn.

Start the message with one command. Ordinary chat is read-only. Use
`/review REQUEST` for analysis or `/discover REQUEST` to save inferred
additions. The server checks your access and the Agent's role.

Use `/edit REQUEST` with the Coordinator to revise or remove inferred
entries. For example, send `/edit Set the disabled cache resource to 16 GiB`
or `/edit Remove the obsolete campaign nightly`. Include any reference
updates in the same request. The Agent proposes the changes and the server
validates the complete definition before saving it.

Use `/approve KIND KEY [@REVISION]` to approve exactly one entry through
the Coordinator. Operators and owners can approve an Operation
(`operation`), an Expected Behavior (`expected_behavior`) or a Test Case
(`case`). Only Target owners may correct, remove or approve the following
inferred drafts.

| Kind | Eligible entry |
| --- | --- |
| `host` | Host without a binding |
| `resource` | Disabled Resource |
| `parameter` | Parameter |
| `matrix` | Spec Matrix |
| `campaign` | Campaign that has not been retired |
| `program` | Inactive Target Program clone |

The aliases `action`, `behavior`, `expected-behavior` and `dimension` also work.
A Program correction must keep the original parent and kind and leave the
clone inactive. Review the key and revision with `airstrike target "$target"`.
For a Campaign with the key `smoke` at revision 12, send the following approval.

```sh
printf '%s\n' '/approve campaign smoke @12' | airstrike message "$target" -
```

The optional `@12` rejects approval if the Target revision has changed.
Approval protects the entry from Agent edits without calling a model,
binding a Host, enabling capacity, activating a Program or launching a run.
Inspect the outcome with `airstrike messages "$target" --agent coordinator`.

`/run REQUEST` authorizes one launch. Use `/iterate` with an optional goal
only when the fixtures are safe to repeat. The Coordinator prepares a
scoped run and waits for final evidence. It may add selected deterministic
assertions and run the same steps once more, then stops. `interrupt` stops iteration. Use
`control` separately for jobs already accepted. Summaries appear in chat
only when requested.

Owners manage access with `members TARGET` and
`member TARGET PRINCIPAL viewer|operator|owner|remove`. Inspect decisions
with `incidents TARGET`. Supply the reviewed incident revision to
`incident TARGET INCIDENT COMMAND --revision N`. Use `--note-file FILE`
for a note or proposal. Investigation and review can involve Agents.
Resolution requires a verification note and `--confirm-resolution` because
it may release a quarantined resource.

## Automation and recovery

The CLI writes JSON to stdout for API records and diagnostics to stderr.
Reports and exported files retain their original contents. Terminal output
neutralizes control characters. CLI text inputs and HTTP responses are
bounded to 64 MiB each. Each HTTP request times out after 60 seconds.

| Exit | Meaning |
| --- | --- |
| 0 | Command completed |
| 1 | API, configuration, file or transport error |
| 2 | Command-line syntax error |
| 3 | Write outcome uncertain |
| 4 | Conflict with server state |
| 5 | `run --check` rejected the run state, verdict or provisional evidence |

Writes get a random idempotency key. On uncertain delivery, inspect current
state and the returned request key. To replay, use `--request-key UUID`
with the exact same operation, revision and input. For a conflict, fetch the
current snapshot and review the change again. A changed request needs a new
key. The client never automatically repeats a write.

## Use the SDK

```rust,no_run
use airstrike_sdk::{Client, Error, model::LaunchScope, preview_cells};

#[tokio::main]
async fn main() -> Result<(), Error> {
    let client = Client::from_env()?;
    if let Some(target) = client.targets().await?.first() {
        let plan = client.preview(target.id, &LaunchScope::default()).await?;
        for cell in preview_cells(&plan) {
            println!("{} {}", cell.light.symbol(), cell.status_label());
        }
    }
    Ok(())
}
```

Clone `Client` to share its connection pool. Use `Client::with_key` only
for one operation and its exact replay. Use `matrix_cells` on frozen runs
and `preview_cells` on working plans. Group counts are per selected
obligation. An active marker can coexist with a red failure light. Apply
`display_text` to untrusted text and `save_export` to user-selected paths.

For a live Target view, read `client.event_cursor(target)` before loading
the first history page with `client.runs_page(target, 50, None)`. Merge
`client.open_runs(target)` by run ID to include older work still in progress.
Use the last ID of the original page as the cursor for older history.
Start `client.events` with `EventQuery.after` set to the saved event cursor
to catch changes during loading. Refresh a changed run with
`client.run_summary(target, run)`. Fetch `client.run(target, run)` when
the user opens its evidence.
