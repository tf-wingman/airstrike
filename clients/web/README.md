# AirStrike web client

Open a Target, define what to test and follow each job from its frozen plan
to its evidence. The client uses React and TypeScript. The browser contacts
the AirStrike API for all Target data, provider access and execution.

## Run locally

Use a current Node.js LTS release. From the repository root, build the
client while the shared brand asset is available.

```sh
cd clients/web
npm ci
npm run build
```

Serve `dist/` with the AirStrike server's `web_dir` setting. For frontend
development, run `npm run dev` with the API listening at
http://127.0.0.1:8484. Open the local address Vite prints. Both Vite
development and preview servers proxy `/api` and `/health` to that address.

When the server hosts the web build and enables
[shared access](../../backend/server/README.md#open-a-workspace-without-sign-in)
for this origin, the Target picker opens directly. **Account** identifies
the shared user. The browser clears any saved token for that server.

Otherwise enter the access token issued by the server operator. The browser uses
session storage scoped to the server origin. Sign out through **Account** to
clear it. The theme preference persists in local storage across sessions.
When browser storage is disabled, the current page keeps both in memory.

## Find a workspace

Open one Target to see its navigation. **Chat** is available from the
header while you work on any page.

| Navigation         | Where to go                                                                                                                                           |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Overview**       | See recent runs, coverage gaps and items needing attention.                                                                                           |
| **Test Design**    | **Resources** for Hosts and capacity, **Spec Matrices** for requirements, **Test Cases** for executable steps and **Campaigns** for saved selections. |
| **Test Execution** | **Runs** for jobs and logs, **Results** for evidence and comparisons, **Incidents** for blocked work and recovery.                                    |
| **Automation**     | **Agents** for model connections and roles, **Programs** for built-in procedures and Target-owned clones.                                             |
| **Settings**       | Review the Target definition, revisions and access.                                                                                                   |

## First run

1. Select a Target or create one as an administrator. A source locator
   records what the project is. It grants no filesystem access.
   The server operator configures the allowed source root separately.
2. Open **Test Design → Resources**. Choose **Add host**, bind an available
   execution profile and enable the test role. Use **Capabilities** to
   record attributes a case can require. Each Host belongs to one Target.
   A Target can use several Hosts.
3. In **Spec Matrices**, choose **New matrix**. Pick parameters such as
   Role and Platform. Each row is a configuration. Tick the operations or
   expected behaviors required in that row. In **Test Cases**, add the steps
   that supply evidence for the assertions. The [document checks tour](../../examples/README.md)
   shows how one case covers several cells.
4. Choose **Start run**. Optionally select a Campaign, pin a test Host or
   narrow the case and configuration filters. Review omissions, placement,
   required privileges and any Agent calls before starting.
5. In **Test Execution → Runs**, open a job to inspect trials, attempts,
   logs and artifacts. Use **Results** to compare runs, replay recorded
   evidence or export a report. **Chat** stays quiet until you send a request.

Owners manage access in **Settings → Access**. A new user can copy their
principal ID from **Account** on the Target list before receiving access.
Use **Ctrl+K** or **⌘K** inside a Target to find pages, Hosts, resources,
matrices, expected behaviors, cases, Campaigns, Agents and recent runs.
Paste a record key or a complete run ID. Arrow keys move through the results
and Enter opens a selection.

Each Target initially loads its 50 most recent run summaries. **Load older
runs** expands the shared history for searches, comparisons and selectors.
Paste a complete run ID into **Quick find** to open it directly. **View all
open runs** in **Runs** includes work older than the current history window.
Host reservations and archive warnings also use the full set of open runs.

When an operation's delivery is uncertain, check the latest state before
retrying. The current session reuses the original request key for an
identical retry, including after a reload if session storage is available.
Only the pending key and a request fingerprint are saved. Closing the tab
leaves accepted runs on the server.

## Read and edit a Spec Matrix

Choose a workflow from the title menu. The leading columns show parameter
values for each configuration. The remaining columns show operations or
individual expected behaviors. On a phone, select the parameter count in
the first column to expand the others. See the [JSON field map](../../docs/definitions.md#testing-terms-and-json-fields)
when editing an export.

- **Specification** records what needs testing. Tick a cell, a row or a
  column. **All combinations** opens a [Cartesian product](../../docs/matrix.md)
  in pages of up to 32 rows and 16 columns. Jump by page number or use
  parameter filters across the whole product. Search and bulk changes
  apply within the loaded page. The matrix total counts required cells across
  pages. A handpicked table can tick a column across all matching rows.
  Bulk changes skip inapplicable cells.
- Use the arrow keys to move, Space to toggle and Enter to inspect. The
  inspector also lets you mark a cell undecided or inapplicable. Follow a
  linked case to see the executable steps. One case can serve many cells.
  For a product, edit **Expected behavior for this cell** independently.
  Changing the text clears its assertion links. Select the matching checks
  or leave a visible gap. **Use default** restores the inherited behavior.
- In **Edit matrix**, open a parameter and tick values or choose **Use all
  values**. The preview updates immediately across all parameters. **Supported
  combinations** limits this matrix to compatible rows. **Shared rules**
  manages definitions that may affect several workflows.
- **Default coverage** sets the decision for every product cell that
  inherits it, including future combinations. Review affected exceptions
  before narrowing a domain. For a handpicked table, use **Pick rows** and
  **Add configuration**. Check **New cells** before generating more rows.
- In **Specification**, choose **Use all combinations** to convert a saved
  handpicked table to a product. Review the added configurations and required
  count. Existing decisions survive conversion. The default applies to new
  combinations. Choose **Save changes** to apply the preview.
- **Save changes** records a revision. Save or discard a product draft
  before paging or filtering. Unsaved ticks survive switching views and Targets
  in the current session. Reloading or signing out clears the draft.
  Launches use the saved revision.
- Use the play button on a ticked row to preview that row alone. **Run
  matrix** previews all saved ticks in this matrix, including rows hidden
  by table filters. Review the planned jobs, Host and assertions before
  choosing **Start run**. A single case can satisfy several ticks in one job.
- **Execution** opens the frozen revision. A product opens near a selected
  configuration for a matrix run. **This run only** filters the loaded rows
  when a subset was selected. Green means pass,
  yellow needs attention, red means failure, white means not run and blue
  means in progress. A dash has no verdict. Select a light to compare the
  expected and observed values, inspect the job or read its step logs.

The landing page opens the latest run when it matches the working revision.
An explicit specification link opens the editable table. A draft takes
precedence when returning to **Spec Matrices**. Older Targets without named
matrices keep their original coverage view until the first matrix is saved.

## Launch one configuration slice

In **Start run**, expand **Cases and filters** and choose **Use a
configuration slice**. An incomplete preview also offers a shortcut to
preview slice 1 with 64 rows. You can change the slice number and size
before starting. Pairwise coverage requires the entire filtered grid.

Campaign, Host and parameter filters narrow the grid first. Each row
represents one combination of parameter values before applicability rules
and exclusions. For 130 matching rows, slice 3 at 64 rows per slice covers
rows 129 and 130. Check the separate job count before choosing **Start
slice 3**. If the preview is still incomplete, reduce the slice size or
narrow the filters.

Each launch starts one slice. Keep the same Target revision, filters,
coverage policy and slice size when stepping through a series. **Preview
all matching rows** removes the slice while keeping the other filters.
Review the new scope before starting. See the [scale guide](../../docs/scale.md)
for ordering and limits.

## Review provisional grades

When a completed run contains provisional Judge decisions, expand **Judge
calibration** in **Results**. Select an expected behavior and choose **Review grade**
to inspect its rubric, recorded evidence and latest human reference.
**Show history** loads up to 100 references for that trial.

Operators and owners of an active Target can record a pass, fail or
inconclusive decision with a reason of up to 1,024 UTF-8 bytes. A correction
preserves earlier decisions. If someone submits a review while you edit,
read it and choose **Use latest reference** before submitting a correction.
Reviewing grades calls no model and leaves the run verdict and replay intact.

False accepts are measured against human failures and false rejects against
human passes. Both exclude inconclusive human decisions. The rates describe
the reviewed sample. A missing denominator appears as **Unavailable**.

## Work with the Coordinator

Choose **Chat** in the header or press **Ctrl+Shift+L** or **⌘⇧L**.
Drag the left edge of the panel to resize it. Collapse it to keep editing
the page. Drafts stay in memory per Agent until you switch Targets, sign out
or reload. On the Target list, choose a project to open its conversation.

The reference above the message shows what the Agent will receive. In
**Spec Matrices → Specification**, use **Select for chat** and choose a cell
or row label. You can also Alt-click a cell or press Alt+Enter on it.
The highlight follows the exact saved selection. Ask “What does this
check?” or type “Turn on this button in this matrix” and inspect the
preview. **Tick** saves the selected requirement without launching a test.
If you meant to discuss the command, switch **Control** to **Ask** to
quote it. Use **×** to remove a selection or exclude the current view.

In **Chat**, a starter puts a draft in the composer. Review it before
choosing **Send**. Use `/run` with a goal for a single launch. Choose
`/iterate` only when the entire workflow can safely run twice, including
setup, writes and model calls. The Coordinator may add deterministic assertions
and launch one follow-up after reviewing the first run. **Interrupt** ends
the conversation turn. Control any accepted jobs separately in **Runs**.

Choose **Approve** to inspect one entry and endorse its current revision
without calling a model. Operators and owners can approve operations,
expected behaviors and cases. Owners can also approve eligible inferred
Hosts, resources, parameters, Spec Matrices, Campaigns and Programs.
Approval grants no execution access. Editing an Inferred or Approved entry
sets its origin to Manual unless you explicitly change the origin.
Unchanged entries retain their origin. See the [Agent guide](../../docs/agents.md)
for examples and execution limits.

## Deploy static assets

Copy the contents of `dist/` to an HTTPS site. The client uses relative
asset paths and hash routes, so it can run at the origin root or under a
directory served with a trailing slash. Set the directory index to
`index.html`. Keep missing assets and API errors distinct from this file.

The deployment reads `airstrike.json` next to `index.html`. Its default
`{"apiOrigin":""}` sends requests to `/api/v1` on the same origin. For a
separate server, replace the deployed file with a public API origin and
allow the exact web client origin in the server's `origins` setting.

```json
{
  "apiOrigin": "https://api.example.org"
}
```

Use HTTPS for both origins. Local development also supports HTTP on
`localhost`, `127.0.0.1` and `[::1]`. Keep tokens, Target data and server
configuration outside the static files. Cache hashed assets independently
from `index.html` and `airstrike.json`, which need to refresh at deployment.
Include the bundled font licenses under `licenses/`.

## Check changes

```sh
npm run check
npm run format:check
npm test
npx playwright install chromium
npm run test:e2e
```

If Chromium is already installed, skip the browser download and set
`AIRSTRIKE_TEST_CHROMIUM` to the executable path. The browser suite builds
the production app, uses a disposable profile and intercepts API traffic
with test-only records. It requires port 5289 on loopback. To save a
screenshot of each tested workspace, set `AIRSTRIKE_QA_SCREENSHOTS` to a
directory outside the repository.

`src/generated/index.ts` comes from the Rust
[wire contracts](../../contracts/). Regenerate it after changing the
contracts using the `typescript` example in `airstrike-model`. The
contract test verifies the checked-in TypeScript against the Rust types.
