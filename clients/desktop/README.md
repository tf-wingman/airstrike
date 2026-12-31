# AirStrike Desktop

Use the native Rust client to manage one Target at a time, author test cases, start
runs and examine evidence. AirStrike Server performs the work. A scripted run
can start without an Agent, and closing the window leaves an accepted run on
the server.

## Start the client

Start AirStrike Server. Run these commands
from the repository root using stable Rust. The second command builds a release
binary named `airstrike-desktop`.

```sh
cargo run -p airstrike-desktop
cargo build --release -p airstrike-desktop
```

The desktop requires a graphical session and a working OpenGL implementation.
On Linux it supports X11 and Wayland. The minimum window size is 850 by 580
logical pixels.

The desktop connects to http://127.0.0.1:8484 by default. Shared servers open
directly when both token variables are unset. Choose **Switch server** to change
the connection. Leave **Access token** blank for shared access or enter the
token for a protected server and select **Connect**. Use `AIRSTRIKE_URL` or
`--url` to change the server. Supply the base URL, including any reverse proxy
prefix. The SDK appends `/api/v1`. Remote connections require HTTPS. Only
loopback addresses accept HTTP.

For automatic sign-in, set exactly one of `AIRSTRIKE_TOKEN_FILE` and
`AIRSTRIKE_TOKEN`. On Unix, keep the token file private with mode `0600` or
`0400`. For example, with an existing token file, run

```sh
AIRSTRIKE_TOKEN_FILE="$HOME/.config/airstrike/token" \
  cargo run -p airstrike-desktop -- --url http://127.0.0.1:8484
```

The desktop stores only the theme preference in `desktop-theme.json` in the
platform's application configuration directory. Choose Material, Monokai or
Solarized in either light or dark mode. Use **Sign out** to clear the active
session. Ctrl+Q or Command+Q closes the window.

## From a Target to a run

Each Target opens on **Overview**. **Test Design** groups Resources, Spec
Matrices, Test Cases and Campaigns. **Test Execution** groups Runs, Results
and Incidents. **Automation** contains Agents and Programs. Open **Settings**
to manage the current Target.

1. Open a Target or use **New Target** as an administrator. Source metadata
   identifies the project. The server operator separately authorizes access to
   its source, Host bindings and commands. Switching Targets discards unsaved
   drafts and selections.
2. In **Resources**, owners can declare dedicated Hosts and attach
   resources. Use **Bindings** to inspect the available local and SSH
   connections. **Capabilities** lists what a Host provides. A test
   case can require matching capabilities. Select a Host and choose **Probe**
   to check its availability.
3. In **Spec Matrices**, define what each configuration must do. In
   **Test Cases**, add steps that exercise operations and assertions that
   verify expected behaviors. One test case can cover several cells. For a
   **Browser** task, enter the starting URL and add browser interactions in
   order. Use role, label, text, test ID, placeholder or CSS locators. Uploads
   refer to operator-staged files on the worker. Use **Campaigns** to save a
   selection of test cases and configurations for repeated runs.
4. In **Runs**, open **Plan a run** or use **Start run** from Overview, a
   Host, test case or Campaign. The preview shows how the filters combine,
   which jobs would run and what would block them. Review the current revision
   before pressing **Start run** on the plan. The accepted run keeps its own
   frozen definition.
5. In **Runs**, choose a whole run or an individual job. Hover over a
   disabled control to see why it is unavailable. Open a specific attempt or
   click **Log context** beside an assertion. This finds and holds the first page
   for the exact step. Choose **Follow** for live output. **Pause follow**
   pauses the view while execution continues.
6. In **Spec Matrices** select **Execution**, choose a run and click a light
   to inspect assertions and jobs. Green means pass, red means fail, yellow needs
   attention, white means no execution yet and blue means running. A dash
   carries a planning or selection label. **Results** offers reports, exports
   and assessment replay. Exports require a new destination path.
7. If a finished run includes provisional Judge decisions, select **Review
   Judge decisions** in **Results**. Compare counts by expected behavior.
   Inspect the current reference or up to 100 past decisions for a trial. Operators
   and owners can add a reference or correct one on an active Target.
   Choose pass, fail or inconclusive, explain why in up to 1024 UTF-8 bytes
   and press the save button. A correction appends a decision. It preserves
   the official verdict and the original provisional status. No model runs.
   If another reviewer saved first, refresh references and review their
   decision before discarding your draft and preparing a new correction.

## Build a Spec Matrix

1. Open **Edit rules** to create shared parameters, operations, expected
   behaviors and exclusions. Choose **+ Add matrix**, give it a key and
   name, and select the parameters to display. For example, a document
   editor might use Platform and Format as its first two columns.
2. Select an operation such as Open to group its expected behaviors, or
   expand **Expected behaviors** to choose them individually. Changing
   **Parameter values** updates the supported configurations. A new matrix
   uses a [Cartesian product](../../docs/matrix.md). Coverage starts undecided.
   **All combinations · default** changes every inherited decision, including
   future rows. When profiles exist, each row must match a complete profile.
   On a handpicked table, **Use all combinations** converts it to a product
   and preserves decisions on existing rows. Review any removed exceptions
   before choosing **Save revision**.
3. Under **Specification**, tick required cells. An empty box means
   deliberately off, `?` means undecided and `—` means inapplicable.
   The left checkbox toggles a row. A column header toggles all matching
   rows for that column. **Tick page** affects the visible rows across
   every column. **Tick matches** includes matching rows on other pages
   of the loaded block. In a product, **Previous rows**, **Next rows** and
   **Go to row** load another block. Filters and bulk edits stay within
   the block. Bulk edits skip inapplicable cells. Save or discard the draft
   before changing blocks. A newer revision requires a fresh edit.
4. Select `›` to inspect a mapping. The `!` flags a missing expected behavior
   or test case. Use the **Review** button to step through gaps. **+ Test case**
   prefills the configuration and expected behavior. Choose a task and supply a
   unique test case key before saving.
5. Choose **Select for chat** and click a cell or row label. This attaches
   the exact configuration and revision to the Coordinator draft. Esc cancels.
   **Ask about cell** in the inspector also attaches the selected cell.
   Ask a question or type “turn on this button in this matrix”. Review the
   proposed change and choose **Apply change**. The server updates the
   saved tick without a model call or a test run. Frozen evidence, unsaved
   edits and approved entries are read-only for these controls.

Once a Target has named matrices, only ticked requirements contribute
work. A shared requirement stays in scope while any table requires it.
Targets without named tables retain automatic coverage of applicable
combinations. **Execution** always uses the run's frozen definition.

## Run one configuration slice

In **Plan a run**, choose the Target, Campaign or Host. Open **Restrict test
cases, expected behaviors or configurations**. Apply any parameter filters,
then select **Choose one configuration slice**. Slice numbers start at 1. Each
slice covers 1–16,384 rows, with 64 suggested. Pairwise coverage requires
the full grid, including when inherited from a Campaign.

Preview one slice at a time. The inclusive range counts configurations
after filters and before exclusions and applicability checks. For example,
slice 3 at 64 rows per slice covers rows 129–137 of a 137-row grid. The
job count can differ from the row count. Press **Start run** to launch
only that preview.

**Plan another slice** copies the filters and slice into the current Target
revision for manual editing. Compare the new preview if that revision changed.
Whole-run retries and reruns reuse the frozen slice. Retrying one job creates
a linked run for its exact configuration and prerequisites.

## Programs and Agents

- **Programs** identifies the shipped implementation and its contract. Clone
  an eligible extension into the current Target before editing. Clones start
  inactive. Changes apply to future plans.
- **Agents** shows provider availability, model choices and reasoning settings
  supplied by the server. Use **Chat** or Ctrl/Command+Shift+L on any
  Target page to toggle the right panel. Drag its left edge to resize.
  Switching pages or collapsing the panel keeps your draft for each Agent.
  Changing Targets or signing out clears drafts.
  **Ask Coordinator** attaches the selected item. **Use current view**
  replaces an attachment. Direct requests such as “disable this test case”
  require **Apply change**. Ctrl+Enter or Command+Enter sends read-only
  messages. Ordinary questions and
  `/review` request read-only analysis. Depending on the role, `/discover`
  and `/edit` can change the definition, and a Coordinator's `/run` can
  create work and launch one run. For fixtures that are safe to repeat,
  `/iterate` with an optional goal authorizes a first run, an evidence review
  and up to one additional run with new assertions. Interrupting the Agent stops
  iteration. Use **Runs** for work the server already accepted.
  Changes and launches require the explicit button in the composer.
- Select **Draft approval** on an inferred entry to prepare a Coordinator
  message pinned to the revision you reviewed. Check the key and select
  **Approve entry** to send it. This shortcut preserves any unsent draft.
  To start from **Approve** in Coordinator chat, use `/approve TYPE KEY`
  with `operation`, `expected_behavior` or `case`. Target owners can also endorse
  inferred drafts with `host` (unbound), `resource` (disabled), `parameter`,
  `matrix`, `campaign` (active) or `program` (inactive copy). The server also
  accepts `expected-behavior`. Generated drafts keep the original `action`,
  `behavior` and `dimension` tokens for compatibility. The client pins the displayed
  revision unless you supply it explicitly, as in `/approve matrix documents @7`.
  Approval never activates a draft or calls a model. For all nine types,
  saving a direct edit to an inferred or approved entry marks it as manual
  unless you explicitly change its origin.
  Duplicates start as manual entries with their own keys.
- **Incidents** keeps its own timeline. Investigation and review can invoke
  Agents. Owners review the proposed effect before granting approval and
  record independent verification for resolution.

## Limits and recovery

- Opening a Target loads its latest 50 run summaries and all unfinished
  runs. **Load older runs** extends the shared history used by Hosts, test cases,
  Campaigns and reports. Search and comparisons use the loaded records.
  In **Runs**, paste a full run UUID and select **Open by ID** to
  open it directly within this Target.
- Refresh after a disconnect. A stale view keeps inspection available and
  blocks new changes. If delivery is uncertain, use **Reconcile request**.
  This resubmits the original body with the same request key. Keep the session
  open until the server responds.
- **Settings** exposes revision history and owner controls. If another
  client updates a definition while you edit it, copy your draft before
  reopening the editor on the current revision.
- Log search and filters operate on the loaded page. Use **Older** and
  **Newer** to move through history. Use the JSON editor for advanced
  definition edits or operations outside this client's field editor.
- The desktop is a source build. Run `cargo test -p airstrike-desktop` for the
  headless UI and request tests. The tests require no running AirStrike
  instance or model provider.
