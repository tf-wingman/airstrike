# Web, desktop and terminal clients

Provide one product through three clients. The web app uses React and
TypeScript with client-side rendering. The desktop and terminal applications
use Rust. All three support the same Target operations, authority checks,
evidence identities and durable conversations. Layout and navigation can
differ. A user can start testing on the desktop, inspect several rounds on
the web and correct one expectation in the terminal.

## Manage each Target independently

Open on a Target picker with the authorized projects and their current
activity. Select one Target to manage it. Each has its own chat, Hosts,
resources, Spec Matrices, cases, campaigns, runs and permissions. Keep the active
Target, source revision and user role visible. Lead with changes since
the last comparable run. Put direct failures, unverified promises, changed
expectations and unsafe resources before detailed case lists.

A useful first screen might say “NetBSD has one contradiction and
34 blocked assignments. Cleanup needs a decision.” Opening the incident
shows the first failed observation, the cleanup error and its affected
assignments. Opening the promise shows its contract and prior comparable
evidence. Keep those paths distinct.

Use these navigation groups in the Target workspace. Keep **Overview** first
and **Settings** directly accessible. Compact clients can group related
views and keep existing keyboard shortcuts.

| Group | Destinations |
| --- | --- |
| Test Design | Resources, Spec Matrices, Test Cases, Campaigns |
| Test Execution | Runs, Results, Incidents |
| Automation | Agents, Programs |

| Workspace | Controls and review information |
| --- | --- |
| Overview | Review coverage and recent activity, start discovery or rescan the Target |
| Settings | Manage source, membership and access, inspect revisions, archive the Target and review retention |
| Chat sidebar | Ask the Coordinator for a report, summary or architecture review. Update, correct, remove or approve details. Choose another Target Agent when useful |
| Resources | Register local or SSH Hosts, manage their resources and grants, inspect current capacity, leases and quarantine |
| Spec Matrices | Manage named tables, choose parameters, generate configurations, tick requirements and inspect results by run |
| Test Cases | Inspect case definitions, revisions, execution history, step results, live and archived logs and evidence. Ask a Case Author for missing coverage |
| Campaigns | Create, edit, duplicate, retire and run saved selections. Inspect included cases, conditions, coverage and prior runs |
| Run preview | Compare scope, exclusions, dependencies, new Agent roles, required privileges, resource demand, stopping rules and unresolved prerequisites across previews and frozen plans |
| Runs | Start, stop, resume, abort and retry jobs. Inspect placement, execution, cleanup and evidence transfer. Reconnect, collect and rerun |
| Results | Show verdicts beside expectations, expand causes, inspect observations, compare versions, replay recorded decisions and export authorized reports |
| Agents | Inspect the Program Tree, provider health, roles, threads, permissions and recent actions. Discover available models and reasoning settings, configure each Agent, suspend or revoke |
| Programs | Filter deterministic core, shipped defaults and Target revisions. Inspect contracts, compare, clone, validate, activate, restore or retire where permitted |
| Incidents | See impact, previous remedies, Solver actions, authorization requests, verification and proposed deterministic improvements |

<a id="chat-hosts-and-spec-matrices"></a>

## Chat, Resources and Spec Matrices

Make chat a collapsible right sidebar on every Target view. Opening chat
keeps the current page, filters, scroll position and unsaved work. On narrow
screens, let the conversation temporarily cover the workspace and uncover
it to pick an item. Keep drafts in memory per Agent. The web directory
must resolve a Target before loading a conversation. Old chat bookmarks
open the sidebar in the appropriate Target.

The client knows which saved item the user means by “this.” Show the
current reference beside the message. Let the user replace or remove it.
In a Spec Matrix, **Select for chat** highlights one cell or row without
changing any ticks. Show the matrix, column, parameters and current state.
Filtering or resizing must never redirect the request to another record.
Discuss a frozen assertion against its original run and job.

Before a direct change, name the effect, including how many cells a row
request changes and how many are inapplicable. Require confirmation of
that effect. Show the accepted revision and redraw from the saved state.
Picking a cell, opening a thread or reading a reply starts no work.
Keep the inventory and Spec Matrices available for direct editing.

- **Resources.** Show a Host tree alongside the flat list and
  resource matrix. Add, edit, verify, disable or retire entries. A Host page
  shows connection method, operating system, architecture, build and test
  roles, health, capabilities, attached resources, available and reserved capacity, active
  jobs and recent runs. Show the impact on active work before retirement.
- **Spec Matrices.** List the Target's named tables with their purpose,
  configuration count, ticked requirements and gaps. Let the user create, rename,
  revise and retire a matrix or ask the Coordinator to populate the list.

### Work in a Spec Matrix

Open a named matrix directly on its table. Keep its name and revision
visible. Use the same row and column identities in both views.

- **Specification** edits the working revision. Offer **Add parameter**,
  **Add operation**, **Add expected behavior** and **Generate configurations**. Pick existing
  definitions or create new ones. Show each parameter in a separate leading
  column, followed by the operation and expected behavior columns. Keep headers and
  row context visible while scrolling.
- **Execution** shows the frozen table for an identified run. Replace
  checkboxes with the status lights below. Select a light to inspect the
  expected behavior, observed result, contributing cases, jobs and logs.
  Show both revision numbers when the working table has changed.

In Specification, toggle a checkbox by click, tap or keyboard. Provide
separate controls for opening the rule and for ticking or unticking an
entire row, column or filtered selection. Add, revise or remove rules for
one cell or a group. Show mixed selections, inherited rules, profiles,
exceptions, fixtures and the coverage change. Follow the
[bulk edit rules](SPEC_MATRIX.md#tick-and-untick-requirements). Keep a
visible distinction between an unticked cell, an undecided cell and an
inapplicable one.

Pivot by subject, state or environment without changing what is counted.
Preserve filters and selection when moving between views where the same
configuration exists. If it is absent, identify the difference between revisions.

## Appearance and matrix status lights

Offer the same six themes in the web, desktop and terminal clients.

| Family | Light | Dark |
| --- | --- | --- |
| Material | Material Light | Material Dark |
| Monokai | Monokai Light | Monokai Dark |
| Solarized | Solarized Light | Solarized Dark |

Apply a theme immediately to navigation, chat, editors, tables, logs and the
matrix. Remember the user's choice per client across restarts and Target
switches. Preserve the current selection and scroll position. In terminals
with limited color support, approximate the palette and retain text and
symbols even in monochrome.

Show a persistent legend in the Spec Matrix's Execution view. A light describes the
[result](RESULTS.md) for the displayed scope and run. Show its label or
symbol on the cell and expose the precise state and reason on focus.

| Light | Symbol | Meaning |
| --- | --- | --- |
| Green | ✓ | PASS. All selected obligations in the cell passed. Label a verified refusal as a pass |
| Yellow | ! | Needs attention. Identify BLOCKED, ERROR, INCONCLUSIVE or partial evaluation explicitly |
| Red | × | FAIL. Evidence contradicts a required behavior |
| White | ○ | NOT RUN. Selected work has not started. Show queued or the final reason it never ran |
| Blue | ▶ | RUNNING. Evaluation is in progress |

Use the same meanings in all themes. Outline white lights on light surfaces.
Use a labeled dash for excluded, unselected, inapplicable or unspecified
cells. Never imply these have passed or are queued. Keep job states such
as Stopped and Aborted alongside the assertion outcomes they left behind.

A grouped cell shows counts by state. Keep a red light for any failed
obligation and a blue activity marker while others are still running.
Without failures, show blue while active. Once idle, show white if every
selected assertion is NOT RUN, green if all selected obligations passed, and
yellow for incomplete or unresolved results. Empty selections use a dash.
For example, nine passes and one block show yellow
with both counts. Selecting a light opens the corresponding assertions.

## Start a test run manually

Expose **Start run** on the Target overview, Campaign page, Host page and
Runs workspace in all three clients. Starting scripted work requires no
chat session or connected Agent. Every request belongs to exactly one Target.

| Start from | What the user selects | What runs |
| --- | --- | --- |
| Target | A Target and source revision or build | The Target's test scope under its selected coverage policy. The Executor places jobs on eligible Hosts |
| Campaign | A named Campaign in this Target | The cases and configurations selected by that Campaign revision, with their prerequisites |
| Host | A specific test Host in this Target | Compatible work with that Host pinned as the primary execution Host. List any separate build or supporting Hosts |

A **Campaign** saves a name, a selection of test cases or expected behaviors,
configuration filters and a coverage policy. For example, “Reader regression”
can select the expected behaviors for opening, reading and refusing writes
on supported reader platforms.
Users can narrow a Campaign to one Host for a single launch without
changing the saved Campaign. Show the intersection and any omissions.

The launch view shows the active Target, source or artifact, scope, selected
cases and jobs, expected Hosts, required privileges, excluded combinations
and blockers. Explain an empty selection and provide a way to change it.
Starting freezes the resolved selection and any Host constraint in the
plan. Later Campaign edits affect future runs. If a pinned Host becomes
unavailable, report the wait or blocker. Never silently move that job to
another Host. Link the accepted request to its run and live matrix.

## Control a job

A **Job** is one planned assignment in a particular run. Its trials and
attempts remain individually inspectable. Open jobs from the run, Host,
case history or a matrix cell. Show the Target, run, Host, current step,
elapsed time, wait reason and available actions. Make it clear whether a
command targets one job or the entire run.

| Job command | Client behavior |
| --- | --- |
| Start | Submit a ready job for scheduling. From a case definition, choose a configuration and start a scoped run with its prerequisites |
| Stop | Show Stopping until the Executor reaches a safe boundary. Stopped work can resume |
| Resume | Continue a stopped job after revalidating its environment and recorded progress |
| Abort | End the job and initiate cleanup. Show Aborting until the Executor accounts for the interruption. An aborted job cannot resume |
| Retry | Start another authorized attempt or a linked rerun under the [Executor rules](EXECUTION.md). Show which will happen and preserve the original logs and outcome |

Display disabled actions with reasons. Wait for server acknowledgment
before showing a new state. After a disconnect reconcile pending commands
by request ID. Stopping one job leaves unrelated jobs running.

## Inspect a test case and its logs

Open a case directly or follow a matrix cell to its contributing cases.
When several jobs contributed, list them by configuration, Host and result.
Keep the originating run, matrix filters and selection when navigating back.

| Case view | What the user can inspect |
| --- | --- |
| Definition | Purpose, mapped operations and expected behaviors, inputs, fixtures, requirements, ordered steps, assertions, driver or script, judge if used and pinned revisions |
| History | Runs by Campaign, build, configuration and Host. Compare the current definition with the one that actually ran |
| Execution | Job, trial and attempt timeline with step durations, expected and observed values, blocking causes, cleanup and retry links |
| Logs | Follow live output or open an earlier attempt. Search text, filter by phase, step, source, severity or time, and jump from a failed assertion to its log context |
| Evidence | Open authorized artifacts, structured observations, tool receipts and sanitized reproduction inputs |

Keep setup, case output, standard error, worker events and cleanup
distinguishable. Preserve timestamps, source and sequence. Pause following
the live log without stopping the job. Resume from the last cursor after a
disconnect and page through older output. Mark missing, truncated, redacted
or expired portions explicitly. Render untrusted output as inert text in
every client, including terminal escape sequences. Apply the Target's
access and redaction rules to viewing, copying and exporting logs.

## Review when the user asks

No round ends with a mandatory handoff. Results and incidents accumulate in
their workspaces. Opening a client does not post them to chat. A user can
ask the Coordinator at any time, even during a run.

| Example request | Response |
| --- | --- |
| “Summarize what changed over the last three rounds.” | Group the important changes, failures, blockers and unresolved assumptions. Separate test changes from product changes |
| “Give me the macOS report for this build.” | Use the recorded plan, coverage, outcomes and evidence for that scope. Identify work still in progress |
| “Review the architecture of our tests.” | Trace the design from promises through cases, resources and Programs. Highlight duplication, unsupported assumptions, avoidable complexity and missing coverage |
| “Review the Target's architecture against what we're testing.” | Compare the authorized source revision with tested components and interactions. Link findings to source and observed evidence |

Requests for information leave the suite unchanged. When the user gives
an instruction, resolve the affected details and apply it through the same
Target commands as direct editing. For example, “Approve the persistence
assertion, accept any clear permission refusal and remove the export suite”
endorses one assertion, revises a rule and retires a suite from future plans.
Keep historical runs intact. Resolve ambiguity only where it affects the
requested change. Users need no separate approval pass over unrelated work.

## Interaction rules

- Use the [Program catalog](PROGRAM_CATALOG.md) for role names in both
  dashboards. Group implementations by role and show the selected revision,
  owner and activity. Expand an Agent role to see its configured instances
  and threads. Distinguish a role with no active work from an unavailable
  implementation. Link each invocation to its caller, inputs and outputs.
- Changing Target closes current streams and clears or partitions cached data,
  pending approvals, drafts and selections. Recheck membership on reconnect
  and deep links. Never apply an old action to the new context.
- Attach chat to a Target and role. A cell or incident can supply optional
  context. Display the [resolved provider configuration](AGENT_RUNTIME.md).
  Show planned effects and cited evidence beside proposed changes.
  Accepting a suggestion and granting a privileged operation are separate
  commands. Make stale, denied and unavailable states actionable.
- Give the [Program classes](PROGRAMS.md) distinct actions. Core shows its
  release and configuration contract. A shipped extension offers “Clone
  into this Target.” Editing a clone shows its origin and active bindings.
  Explain why changing a parser can affect evidence while changing the
  report layout cannot alter the verdict.
- Begin with grouped rules and differences. Fetch slices and server-computed
  totals for large matrices. A page of rows cannot stand in for the full
  denominator. Preserve filters, scope and unit in links and exports.
  In the terminal, offer row summaries and keyboard drill-down for wide
  matrices. Provide accessible names, focus order and text alongside color.
- Keep read-only inspection available when a provider is offline. Mark stale
  data after a backend disconnect. Reconcile before retrying any mutation.
  One client's disconnect cannot stop an accepted run.

## Service contract

Use a versioned request API and a resumable event stream. Require sign-in by
default. When an operator explicitly enables shared access, open the workspace
directly. Attribute every action to the configured principal and enforce its
Target memberships. Never embed a token in the client build.
The server supplies capabilities and allowed commands. Always enforce them
again on the server, including for Agent tools. A client never sends raw
provider credentials or an arbitrary shell command to a general executor.

| Exchange | Required contract |
| --- | --- |
| Read a matrix | Target, matrix ID, revision or run, filters, grouping and cursor. Return immutable view identity, scoped totals and next cursor |
| Generate configurations, tick or untick requirements | Target, matrix ID, base revision, parameters or cell selection, requested change and request key. Return affected and skipped counts, new revision or conflict diff |
| Apply a change or user decision | Target, base revisions, structured edits or approval scope and request key. Return the recorded decision, resulting revisions or a conflict diff |
| Preview and start a run | Target, build or source, optional Campaign revision, optional primary Host and coverage policy. Start with the preview digest and request key. Return the run ID or a stale preview conflict |
| Control work | Target, run, job or explicit whole-run scope, command, expected revision and request key. Return operation ID, state, available commands and any successor attempt or run ID |
| Answer an approval | Target, request ID, exact effect digest, decision and authority. Expired or changed requests cannot be reused |
| Subscribe | Authorized Target stream plus last sequence. Deduplicate events, detect gaps and refresh a consistent snapshot when history is unavailable |
| Read or follow logs | Target, run, job, trial, attempt, filters and cursor. Return ordered, redacted entries with source, step references, gap markers and continuation cursor |
| Read evidence | Target, authorized object version and intended use. Return a scoped read or redacted derivative with integrity metadata |

Include a stable error code, safe explanation, correlation ID and available
next actions. Differentiate stale state, unsupported capability, forbidden
action, unavailable resource and uncertain delivery. Avoid disclosing whether
an inaccessible Target or object exists.

## Static web delivery

Build static assets with no rendering server requirement. Configure the
backend origin at deployment without embedding secrets. Keep all Target
data behind authorized service requests. Support direct navigation and
refresh through hash routes or an explicit SPA fallback for application
routes. Preserve genuine missing asset and API errors.

For a future AWS deployment, a private S3 bucket behind CloudFront with
origin access control is a suitable option. Use an S3 bucket origin for that
configuration. S3 website endpoints lack HTTPS support. Restrict API origins
and session handling to the deployed clients. The static site has no direct
access to SSH, PostgreSQL, provider ports or evidence buckets.

AWS describes the website endpoint limitation at
https://docs.aws.amazon.com/AmazonS3/latest/userguide/WebsiteEndpoints.html

CloudFront origin requirements are at
https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-restricting-access-to-s3.html
