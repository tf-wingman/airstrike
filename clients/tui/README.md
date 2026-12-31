# AirStrike terminal client

Start a server. From the repository root run

```sh
cargo run -p airstrike-tui
```

The default server is http://127.0.0.1:8484. Use `--server` or `AIRSTRIKE_URL` to select another origin. A reverse proxy prefix is supported. The SDK adds `/api/v1`. Use HTTPS for remote servers. Plain HTTP is accepted on loopback only.

Shared servers open directly when both token variables are unset. If the server requires sign-in, paste the access token at the masked prompt and press Enter. Automation can supply exactly one of `AIRSTRIKE_TOKEN` or `AIRSTRIKE_TOKEN_FILE`. Protect the token file with permissions `0600` or `0400` on Unix. Tokens stay out of command-line arguments, reports and client settings.

```sh
export AIRSTRIKE_TOKEN_FILE="$HOME/.config/airstrike/token"
cargo run -p airstrike-tui -- --theme solarized-dark
```

Use `--target` with an authorized Target UUID to open its overview directly. Use `--no-color` or set `NO_COLOR` to a nonempty value for monochrome output. The minimum size is 32 columns by 10 rows. At 112 columns by 20 rows a workspace sidebar appears.

## First session

1. Choose a Target with ↑ or ↓, then Enter. An administrator can press `a` on the picker to register one. Target owners can edit metadata with `e` on Overview, manage membership with `w` and restore archived Targets.
2. Press `h` for Resources, then `b` for trusted connection profiles. Select a profile and press `a` to register a dedicated Host. Owners can declare unbound Hosts for planning. Execution needs an enabled profile on the server. Select a Host and press `v` to request verification. Enter shows associated resources and run history. Use **Capabilities** to describe which jobs a Host can run. Press `x` for the list of other resources.
3. Press `m` for Spec Matrices. Use `A` for Operations, `B` for Expected Behaviors, `X` for Parameters and `Z` for Exclusions. Add an operation and an expected behavior. Open the expected behavior and press `a` to create a test case with both keys filled in. Review the task, matcher and required Host grants before launching.
4. Press `1` then `s` to preview the Target. To preview one Campaign, Host, test case or expected behavior, select it in the corresponding list and press `s`. Use `S` for a narrower scope, such as a Campaign pinned to a Host. Inspect omissions, placements and blockers. On the preview press `s` again, then `y`, to start exactly that plan.
5. Open a run, then a job and an attempt to see the steps, expected values, observations and evidence. Press `M` on a run to open its live matrix. Press `v` for the report under Results.

## Keyboard reference

| Keys | Effect |
| --- | --- |
| `Space`, `?`, `!` | Open contextual actions with disabled reasons, keyboard help or the last notification |
| `1` to `5` | Overview, Spec Matrices, Test Cases, Campaigns and Runs |
| `6`, `8`, `9`, `0` | Resources, Agents, Programs and Incidents |
| `m`, `h`, `t` | Open Spec Matrices, Resources or the Target picker |
| `c` or `7`, F6 | Toggle the chat panel, switch focus between chat and workspace |
| F4, F6 while composing | Inspect the attached selection or pause the message |
| Tab, Shift+Tab | Next or previous workspace, or move between editor fields |
| ↑ ↓ or `k` `j`, Page Up, Page Down, Home, End | Move through rows or the full-screen reader |
| Enter, `i`, ← → | Open the selected item, toggle full detail or scroll the inspector |
| `/` | Filter loaded rows by all typed words, including details. Press Enter to apply |
| Esc | Close the current overlay, clear a filter or go back to the previous selection |
| `a`, `e`, `E`, `y`, `D` | Add, edit, edit JSON, duplicate or remove the selected working record where available |
| Ctrl+A, F2 or Ctrl+S | Select the current field or submit the editor. Esc twice discards a changed draft |
| `r`, `R` | Refresh or reconcile an uncertain request with the same body and request key |
| `T`, Ctrl+T | Cycle Material, Monokai and Solarized in light and dark themes. Ctrl+T works in an editor |
| `q`, Ctrl+C | Quit. Accepted runs continue on the server |

The active row and workspace determine the commands. Press Space to see them. Text entry takes precedence over navigation, so typing `q` in a field edits the field. Use ← or → on choices and Space on toggles. List fields accept comma-separated keys. Object fields and ordered test case steps accept JSON. The complete record remains available with `E`. On Overview, `u` opens the entire working definition. For Settings, use `z` to compare revisions or `w` to manage members. You can open a historical revision in the editor. Saving creates a revision for future plans.

When creating a test case, press F2 to move from its metadata to the first step. Select a command, HTTP request, browser workflow, sandbox script, Agent or echo driver with ← or →. Press Enter to configure its inputs. The final F2 submits the test case and step together. Later, open a test case and press `a` to append a step. Select a step and press `w` to change its driver or inputs, or `X` to remove it. Edit the test case's ordered steps as JSON when renaming or reordering dependencies together.

Open an entry to see whether it is manual, inferred or approved. Saving direct edits to an inferred or approved Host, resource, parameter, operation, expected behavior, test case, Campaign or Program marks the changed entry as manual unless you explicitly change its origin. This includes adding, editing or removing test case steps. Unchanged entries retain their origin. Duplicates start as manual entries.

When editing JSON with `E` or `u`, use the existing field names.

| Terminal label | JSON field |
| --- | --- |
| Parameters | `dimensions` |
| Configurations | `variants` in a Spec Matrix |
| Operations | `actions` |
| Expected Behaviors | `behaviors` |
| Assertion | `check` in an expected behavior |
| Capabilities | `labels` on a Host or test case |

## Preview one configuration slice

For a large grid, press `S` on Overview, a Host or a Campaign. Set the Campaign, Host and parameter filters, then enter **Slice number** (1–4294967295) and **Rows per slice** (1–16384, default 64). Shift+Tab twice from the first field jumps to the slice number. Leave both fields blank for an ordinary preview. Pairwise coverage needs the full grid, including when inherited from a Campaign.

Press F2 to preview. `Slice 3/3 · rows 129–141 of 141` means the last slice of a filtered grid with 64 rows per slice. Row numbers include both endpoints and precede exclusions and applicability checks. Results and coverage describe the displayed slice. If a preview is truncated, reduce its size or narrow the filters.

Use `e` to edit the requested scope or `p` to recompute it. Press `s`, then `y`, to launch just the reviewed slice. Other slices require separate previews and launches. Retrying a run reuses its frozen slice. Retrying one job narrows the linked run to that job and its original prerequisites.

## Spec Matrices, runs and results

Workspace `5` loads the 50 newest runs and every unfinished run, including stopped work. Press `n` to add 50 older runs at a time. The same shortcut expands history on Host, test case and Campaign detail pages. Filters and comparison views use the runs loaded so far. A count labeled “loaded” excludes unseen history. Refresh keeps earlier pages and the selected row. Opening Activity with `g` on Overview reads a recent window of event sequences. Live updates start at the cursor captured before the workspace opened.

Press `G` on the run list to open a known run UUID in this Target, even before loading that part of the history. Press `P` on a linked rerun to see its parent. A run lists linked successors from loaded history. Use `n` on that run to include older pages.

Each named Spec Matrix defines the requirements for one capability. Test cases implement those requirements. Press `m`, choose a table and press Enter. Use ↑ ↓ to select a configuration and ← → to choose an operation or expected behavior. The pinned columns show the parameter values of each configuration. Use `/` to filter by parameter name or value and `i` to read details, including names clipped to fit the terminal. Press `g` for the matrix list.

Press `a` in the list to create a matrix or `e` to rename it and edit its layout. Enter parameter keys in the order you want them displayed. Use `action:save` for a whole operation or `behavior:persists` for an individual expected behavior. Select one level per operation. The value subsets field defaults to all parameter values. A subset such as `{"role":["Viewer"]}` narrows just this table.

New tables default to an undecided [Cartesian product](../../docs/matrix.md). A change to the matrix default affects all cells inheriting that decision. A change to the value subsets updates the available combinations. When profiles exist, each configuration must match at least one whole profile.

Use `[` and `]` for previous and next blocks of a large product. Search and filtered bulk edits operate on the loaded block. A whole-column edit changes the default across the product and preserves inapplicable cells. Inspect a cell with `i` to see its effective expectation.

Choose **Keep existing rows only** for a handpicked list. Inside a handpicked table press `a` to add one configuration or `G` to convert to all combinations. Choose whether new rows start undecided, ticked or unticked. Reordering columns preserves decisions. Removing columns or changing parameters can drop exceptions. Review the counts with F2 before confirming. Creating the first matrix limits future plans to ticked requirements. Test cases remain separate and reusable.

Press `D` on a matrix in the list to retire it. Earlier results and revisions stay available. Removing the last matrix restores implicit coverage across shared parameters. If any test cases are active, choose whether to disable them in the same edit or cancel retirement.

Press `C` on a matrix or cell to draft a Coordinator question with its revision and selection. A frozen cell includes the full run ID. Owners can press `U` on an inferred working matrix to draft `/approve matrix KEY @REVISION`. Direct edits mark the matrix as manual.

In the working table, `x` saves a tick or untick at the displayed revision. Press `v` to choose any state for one cell, including undecided and inapplicable. Press `b` for an entire row or column. After filtering, you can also edit a single column or all cells in matching rows. The entire-column option includes hidden rows. Press F2 to review counts and `y` to confirm. Bulk edits skip inapplicable cells.

The Specification view shows the working revision. Press `M` for the latest Execution or choose a run in workspace `5` and press `M`. Results use the table frozen with the run. Enter opens the exact obligations, contributing test cases and jobs for the selected cell. Press `l` on a single-job cell or on one of its jobs to open logs. Press `w` in Execution to switch back to the working table.

Targets without named tables retain the grouped preview. Press `g` to switch between its list of cells and a grid grouped by configuration. The filter count is only a count of matching rows.

| Symbol | Meaning |
| --- | --- |
| ✓ Green | All selected obligations passed |
| ! Yellow | Blocked, error, inconclusive, partial evaluation or missing result |
| × Red | At least one failed. A separate blue ▶ marks other assertions still running |
| ○ White | Selected but unstarted |
| ▶ Blue | Evaluation in progress |
| – Dash | No selected result. Review the mapping, exclusion or coverage gap |

“Provisional AI” flags a recorded model judgment in a run, job or assertion. Open its attempt to see the grade, model, reasoning setting, rationale and citations. Replay uses recorded evidence.

Press `K` on a completed run or job with provisional pass, fail or inconclusive decisions to compare them with the latest human references for the run. The list focuses on your selected eligible assertion, attempt or job. Press Enter for evidence or `H` for up to 100 references for that trial, newest first. Press End for comparison counts by expected behavior, Judge, model and rubric. Only reviewed trials contribute to agreement and disagreement counts. Review uses frozen evidence, calls no model and leaves run results and Judge qualification unchanged.

On an active Target, operators and owners can press `e` on a trial to record a human verdict or correct the previous reference. Choose pass, fail or inconclusive with the arrow keys. New reviews start as inconclusive. Press Tab and explain the decision in 1–1024 UTF-8 bytes. Press F2 to review, then `y` to confirm. Corrections retain the prior reference in history. If a reviewer updates the same trial while you edit, close the draft, refresh with `r` and inspect the latest decision before proceeding.

Run controls apply to the whole run on the run page. To affect a single job, enter the job first. The confirmation shows the run and job IDs. Use `s` to start a stopped job, `o` to stop at a safe boundary, `u` to resume, `x` to abort, `y` to retry or `Y` to rerun. A retry of completed work starts a linked run and retains the original evidence.

Press `l` for job or attempt logs, or `L` on a run for all logs. Press `f` to pause or resume following. Moving up or opening a filter also pauses following. Search by source, timestamp, severity, step or message. The client keeps a recent window of up to 500 entries. Use `p` and `n` for earlier and later server pages. Opening a file under an attempt lets you export authorized evidence to a new local path. On a run, `b` requests replay from recorded evidence, and `v` opens the report. Choose `v` for text, `J` for JSON or `H` for HTML, then press `w` to save. Existing files are preserved.

## Chat beside the workspace

Press `c` or `7` from any Target view to open or collapse chat on the right. F6 moves focus between the conversation and workspace. Below 80 columns, F6 switches which one is visible. Each has its own selection and filter. Chat initially selects the enabled Coordinator. Press `b` in the panel to choose a different Agent.

Press `a` to compose a message. AirStrike attaches the Target revision, workspace and selected item when you open the composer. Press F4 to inspect the reference in full, including all parameter values for a selected configuration. A run or job link identifies frozen evidence. The attachment contains no terminal capture, logs or unsaved form text. Plain questions are read-only. Press `C` on a Host, cell, test case or incident to draft a question for the Coordinator.

**Try a matrix change as a Target owner.**

1. Open a working Spec Matrix. Choose a configuration with ↑ ↓ and a column with ← →.
2. Focus Coordinator chat with F6. Press `a` and type `Turn on this button in this matrix`.
3. Press F2 to review the table, parameter values, column and requested change. Press `y` to apply it or `n` to keep editing.

The backend checks the revision and saves the decision without calling a model or starting a run. To change every applicable cell in the configuration, explicitly ask `Untick this row`. Previews, frozen results, approved entries and inapplicable cells stay protected. If the Target revision changes, select the item in the new revision and start a fresh message.

Owners can also ask the Coordinator to switch a selected Host, resource, Campaign or custom Program. Operators and owners can switch test cases and non-Coordinator Agents. Use the management views for Coordinators and recovery Programs.

F6 while composing leaves a draft in memory for that Agent. Navigate, collapse the panel or switch Agents. Press `a` in the original conversation to resume with the **original selection**. Esc twice discards a changed draft. Switching Targets or losing access clears drafts.

## Agents, custom Programs and recovery

Press `8` to inspect roles, configure Agent instances and select discovered models and reasoning settings with `v`. Enter a chat-capable instance to open its panel. Choose a starter for `/review`, `/discover` or `/edit` where supported. Nothing is sent until you submit.

Press `U` in entry detail to draft a Coordinator approval pinned to the displayed revision. Inspect the message, submit it and confirm. In Coordinator chat, use `/approve behavior KEY` for an expected behavior, `/approve action KEY` for an operation or `/approve case KEY` for a test case. Add a revision such as `@7` to prevent approval if that Target changes.

Target owners can use `/approve dimension KEY` for a parameter. Inferred drafts also support `host`, `resource`, `campaign` and `program` with the same syntax. Hosts must be unbound, resources disabled, Campaigns unretired and Program clones inactive. Approval records endorsement without binding a Host, activating a Program or invoking a model.

Press `s` for `/run` to request one launch. Press `w` for `/iterate` with an optional goal. After confirmation the Coordinator can launch a scoped run, inspect its evidence, add deterministic assertions and repeat the steps once. Use fixtures that are safe to run twice. Press `x` to interrupt the Agent turn. Accepted runs keep their own controls under `5`.

On `9`, inspect core roles or press `y` on a shipped extension to clone it into the Target. Give it a fresh key and edit its content. Activate a clone to change future plans. Parsers are also selected by key in test case steps. A parser can change structured observations. Report layouts preserve the recorded verdict.

On `0`, inspect an incident and its timeline. Explicit Solver and Reviewer requests can invoke a model. An owner can approve the displayed proposal or record independent verification and resolve a quarantine. Read the action and revision in the confirmation before pressing `y`.

## Reconnecting

When the backend is unreachable the client marks cached data stale. Press `r` to refresh. After an uncertain write, wait for a successful refresh and inspect the affected object. Press `R` to reconcile the original request. AirStrike reuses its original key and body. The request may take effect if the earlier transmission failed. Resolve the request before switching Targets. Quitting loses the in-memory request key.

The theme preference is stored at `$XDG_CONFIG_HOME/airstrike/tui-theme` or `$HOME/.config/airstrike/tui-theme`. Switching Targets clears local views, drafts, subscriptions and cached evidence. Exported files remain wherever you chose to save them.
