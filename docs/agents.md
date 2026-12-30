# Steering a Target with Agents

Start with one important workflow. Ask the Coordinator to discover the
requirements, run a small test and leave the evidence in AirStrike. Once
the test expresses the right promise, run it from the client whenever you
need it. A scripted case with deterministic comparisons runs without
calling a model.

## Try a readiness check

Suppose your test service responds to `GET /ready` with HTTP 200 and
`{"ready":true}`. The service in this example listens on the worker's
loopback interface at http://127.0.0.1:8080. Substitute your fixture and
the expected response.

1. Create a Target as an administrator and copy its UUID. As the server
   operator, connect [Codex or OpenCode](../backend/providers/README.md)
   for that UUID. For repository discovery, configure a
   [source snapshot](../backend/server/src/discovery/README.md) in the same
   Target entry. A source label in the client grants no file access.
2. Give a [dedicated worker](../backend/workers/README.md) access to the
   fixture origin. This grant covers all supported HTTP methods and paths
   on that origin. Use a disposable test service. Restart the server after
   changing the operator configuration.
3. In **Test Design → Resources**, enroll that binding on a test Host named
   `api` and probe it. In **Automation → Agents**, refresh the provider catalog
   and select a model and reasoning setting for the Coordinator. The initial
   preference is Codex `gpt-6.1-sol` at `high`. An unsupported preference
   blocks the Coordinator.
4. Open **Chat**, choose the Coordinator and send this request.

```text
/run On Host api, check GET http://127.0.0.1:8080/ready once.
Create a case called readiness if needed. Check HTTP 200 and the JSON
boolean at /ready separately. Use deterministic assertions. Run only that case.
```

Look for the saved revision and run ID in the reply. Open the run in
**Test Execution → Runs** to see its frozen definition, jobs, attempts,
logs and individual assertions. A message acknowledgment only confirms
receipt. If a capability is missing, inspect the reply before retrying.

Review outcomes in **Test Execution → Results**. Chat stays quiet when
the run finishes. Ask `Summarize the latest run and cite any failures`
when you want an interpretation. Include a run UUID to select older evidence.
The Agent receives totals, up to eight recent run summaries and eight
recent revision records. For the selected run it also receives counts and
a sample of up to 24 assertions, prioritizing failures, gaps and provisional
judgments. You can select a run older than the recent eight. If none of
the supplied IDs belongs to this Target, no report is attached. Inspect
the recorded evidence for the complete result.

## Discover, correct and approve

Ordinary questions and `/review` are read-only. The sidebar shows when
your message matches a direct switch or a command that can change the
Target. Review the effect before submitting. Send each example separately.
Use the actual keys and revision shown in your Target.

| Request to the Coordinator | Effect |
| --- | --- |
| `/discover Find the main API workflows and missing Host requirements. Cite the source lines.` | Save inferred additions to the working definition. Existing rows stay intact. |
| `/discover Identify the main workflows and build a Spec Matrix for each.` | Populate a new Target. If it already has operations and no matrices, the owner can request the first matrix with `/edit`. |
| `/review Which of these assertions could miss a service that returns 200 while unhealthy?` | Analyze the available evidence without editing or launching. |
| `/edit Correct ready-flag to require the boolean at /ready. Keep the HTTP assertion.` | Revise an inferred expected behavior. The complete definition must still validate. |
| `/edit Remove the obsolete inferred legacy-health case.` | Remove the specified inference. Fix any references in the same request. |
| `/approve behavior ready-flag @7` | Endorse exactly one entry in revision 7. A changed revision rejects this request. |
| `/run Run the readiness case on Host api.` | Prepare and launch a scoped run within current grants. |
| `/iterate Check service readiness on Host api.` | Launch a scoped run and allow one follow-up if the evidence supports adding a new deterministic assertion. |

Chat commands use the [underlying field names](definitions.md#testing-terms-and-json-fields).
Use `/approve action KEY` for an operation, `/approve behavior KEY` for an
expected behavior or `/approve case KEY` for a test case. Append `@REVISION`
to pin the version you inspected.
Approval is a direct user operation and makes no model call. It protects
the entry from later Agent edits. It grants no execution privileges.

Agent additions are working records that you can exercise before approval.
If you directly edit an **Inferred** or **Approved** entry without changing
its origin, AirStrike marks the correction **Manual**. This protects your
work and clears any approval of the old wording. Unchanged entries keep
their origin. You can explicitly choose a different origin in editors
that offer the setting.

Use the Target editor to change manual or approved items or restore removed
keys. A later scan cannot reinsert a removed key. A run request can add
assertions, resolve unspecified expectations and repair inferred steps. It
preserves existing assertions, prerequisites, step order, named commands,
command routes, applicable configurations and pass thresholds. Use `/edit`
for a deliberate change to an inferred expectation. Always inspect important
changes in revision history.

### Tick a requirement in chat

1. As a Target owner, open **Spec Matrices → Specification**. Choose
   **Select for chat** and pick the cell. Picking leaves the tick unchanged.
2. Check the column and parameter values in the Coordinator sidebar. Type
   `Turn on this button in this matrix`, `Untick this cell` or `Toggle this`.
3. Confirm the named action. AirStrike checks the saved revision and previous
   state, changes the selected cell and returns a receipt. No model or test
   runs. A row selection covers all applicable columns in that row.

The same direct controls support Hosts, resources, Campaigns and eligible
Target Program clones for owners. Operators and owners can switch cases
and non-Coordinator Agents. Manage Coordinators and recovery Programs in
their own views. An approved record stays protected.

Use **Ask in chat** on a detail view to attach its saved reference. The
server resolves it within the active Target. The model receives selected
facts without a screen image or your unsaved edits. A saved row number
refers to the full table in the recorded revision, before filters. Frozen
results refer to their original run and job. Reselect after a revision
change. Finish local edits before changing the same matrix in chat.

For a broader request, clear the selection and name the matrix, parameter
values and column in an explicit Coordinator command. For example, send
`/edit In Editing, tick Save for Linux viewers with an active document.`

A tick requests testing of the operation or expected behavior. Use `untick`
to remove that requirement. The Coordinator can change individual cells
of manual and inferred matrices. Edit approved matrices or applicability
rules directly in the Target. If the Agent lacks the exact row in a large
table, attach the cell or change it directly. Earlier runs keep their
original requirements.

When creating a Spec Matrix, describe supported combinations separately
from the rows you want to test now. For example, send
`/edit Create Export with platform and format. Desktop supports PDF and text.
Mobile supports only PDF. Record both profiles. Select only PDF for now
and tick Export on both platforms.`
Selecting text later adds a Desktop row only. A missing Host or case
leaves a gap in testing. It does not change which formats the product supports.
When revising an existing matrix, the Agent must keep its profiles intact.

### Pass a matrix change to a case author

For a new matrix, ask the Specification Agent for a
[Cartesian product](matrix.md#write-a-compact-matrix). Name the operation,
the common rule and the exceptions. The Coordinator can revise a specific
expectation in a working product. For example, select the viewer's Save
cell and request `/edit Require refusal and verify the document is unchanged.`
Text by itself is a requirement awaiting an assertion. The Case Author
can implement tests against existing behaviors. Ask the Specification
Agent or Coordinator for any new shared behaviors.

When you ask for a review or edit, the Coordinator, Specification Agent
and Case Author receive matrix changes since the previous Target revision.
To cover several rounds of edits, state the last revision already reviewed.

| Request | Purpose |
| --- | --- |
| `/review --since 12 Which viewer checks need changes?` | Compare revision 12 with the current working revision, without writing. |
| `/edit --since 12 Update the cases that implement the new viewer rules.` | Ask for a case revision. Recheck any shared steps used by other cells. |
| `/review --since 12 --offset 50 Continue the review.` | Resume at the returned `next_offset` when more changes remain. |

The change list includes shared rules, defaults, layout and individual cells.
It is bounded by size and count. Matching steps are candidates for review,
and a shared rule may affect more cells than a sample shows. Use
`airstrike matrix TARGET diff --from 12 --to 16` to inspect fixed revisions
without a model call. Saving a matrix alone does not schedule Agent work.

For a step that needs a different Host command per format, ask the Case
Author or Coordinator to map each format to its granted command. A selected
row must match exactly one route. If the Host lacks the matching command,
the assignment stays blocked. AirStrike never falls back to a different
format.

### Correct an inventory or planning draft

As a Target owner, you can ask the Coordinator to revise or remove these
inferred entries with `/edit`. Approve them individually when ready. The
examples use revision 12. Substitute the revision you have reviewed.

| Eligible draft | Example approval |
| --- | --- |
| Host with no binding | `/approve host builder @12` |
| Disabled Resource | `/approve resource cache @12` |
| Parameter | `/approve dimension locale @12` |
| Spec Matrix | `/approve matrix editing @12` |
| Campaign that has not been retired | `/approve campaign smoke @12` |
| Inactive Target Program clone | `/approve program parse-ready @12` |

For example, send `/edit Correct the cache requirement to 16 GiB and keep
it disabled.` Review the saved revision before sending the approval. A
Program correction preserves its parent, kind and inactive state. Remove
dependencies in the same edit or the request will fail validation.

Approval leaves Host bindings, capacity and activation unchanged. Older
records without an origin have the same protection as manual entries.
Discovery and run requests cannot overwrite these drafts.

## Allow one unattended follow-up

Use `/iterate` on a disposable fixture where repeating the **whole selected
workflow** is safe. A repeat can include setup, writes and model calls.
Use `/run` for a single launch or a synthetic Echo fixture. For example,
suppose the readiness case only checks the JSON flag and you also require
a successful HTTP status.

```text
/iterate Exercise only the readiness case on Host api.
GET http://127.0.0.1:8080/ready must return HTTP 200 and {"ready":true}.
Add a missing assertion if the first run reveals a gap.
```

You can omit the goal to let the Coordinator pick an important repeat-safe
workflow. The Coordinator stays busy while the first run finishes. You can
close the client and inspect the run later. With complete evidence and an
eligible inferred case, the Coordinator gets one opportunity to improve
coverage. It can append deterministic assertions to steps that already
have selected assertions. AirStrike verifies that the first run captured enough
data to evaluate them. The follow-up keeps the same scope, operations,
configurations, Hosts and existing assertions.

With no new assertion to add, the first run stands on its own.
AirStrike also stops on incomplete evidence, recovery attempts, Target
edits or changed authority. **Interrupt** cancels the pending iteration.
Control accepted jobs in **Runs**. After a server restart,
AirStrike can resume waiting under the original user's grants. It never
automatically resubmits a review that may have reached the provider.

The chat receipt identifies the first run and any linked follow-up. Ask
for a report when you want the results.

## Choose the right Program

Each Target has its own Agents. A Target operator or owner can send a
message to a chat role. Viewers can read Target history. Only an owner can
change Host or Resource inventory, including through chat.

| Chat role | Allowed authoring |
| --- | --- |
| Coordinator | Discover and edit across areas. Only this role handles `/run`, `/iterate` and `/approve`. |
| Discovery | Add inventory requirements, parameters, operations, expected behaviors and Spec Matrices through `/discover` or `/edit`. |
| Specification | Use `/edit` for parameters, operations, expected behaviors and Spec Matrices. |
| Case Author | Use `/edit` for cases and Campaigns. |
| Program Author | Use `/edit` to clone [extension Programs](../defaults/README.md) under new Target keys or revise an inactive draft. |
| Analyst | Answer questions and review evidence. |

An Agent can add unbound Hosts and disabled Resources. A human enrolls
Hosts and enables capacity. Agent proposals cannot edit other Agent
settings, grant worker access, alter exclusions or replace shipped Programs.
Request a new clone as inactive to review it before activation. A recovery
clone always needs human activation.

Four roles run outside chat. The **Test Driver** generates a fresh input.
The **Judge** evaluates a specific rubric against visible evidence. The
**Solver** investigates an incident within the recovery controls. The
**Incident Reviewer** looks for recurring problems that could benefit from
a deterministic procedure. Their consultations use fresh conversations.

## Choose when a model should run

Use scripted assertions for HTTP status, JSON fields, exact answers and known
refusals, even in an AI product. Add a Judge for a property such as an
unsupported promise in a customer reply. A pass or fail requires a reason
and an evidence reference. The Judge can abstain. Generated grades remain
provisional. Replay uses recorded observations and grades without another
model call. [Compare a Judge against human decisions](calibration.md) when
you want to check its reliability.

Use a Test Driver when varying the next input in response to the product
will materially improve coverage. One example is an ambiguous question
about the most recent order. The Driver reads a synthetic order summary,
composes a question, then the HTTP worker submits it. Check the actual
service response. A Driver's text alone cannot prove that a product
interaction took place.

The case author declares the dependency in `requires` and writes a marker
such as `{{step:question.stdout}}`. Only successful HTTP and Driver outputs
from the same attempt are eligible. An output can go to a quoted JSON data
value, an ordinary browser text field or another Driver's goal. These are
real data transfers to the configured service or model. Use synthetic input
and keep credentials out of the fixture. A masked or missing output blocks
the dependent step. See the [complete cases and input limits](definitions.md#using-step-output).

## Conversation and recovery

- Chat history is shared within the Target. A provider connection can relay
  source excerpts, test evidence and conversation history to a remote
  model. Review the provider and source grants before enabling them.
- Each chat Agent accepts one active message at a time. Reusing the same
  Agent key, role and provider can resume its earlier thread. Changing
  the model or reasoning setting keeps that conversation. Choose a new
  Agent key for a separate conversation.
- Interrupt requests cancellation of a turn. The initiating user or the
  Target owner can request it. Use job controls separately to stop or abort
  an already launched test. A saved revision can survive a launch failure.
- If a turn is **uncertain**, inspect Target history, runs and provider
  activity before trying again. AirStrike avoids resubmitting interrupted
  work on restart.

For a terminal workflow, set `target` to the Target UUID and use the
[configured CLI](../clients/rust-sdk/README.md). Read the history again
after the provider replies.

```bash
airstrike models "$target"
printf '%s\n' '/review What checks cover service readiness?' | airstrike message "$target" -
airstrike messages "$target" --agent coordinator
```

## Try the workflow without a model account

On Linux with the [PostgreSQL prerequisites](../backend/db/README.md),
run `scripts/check.sh --postgres` from the repository root. The test
suite uses dedicated test databases. The [iteration example](../backend/server/src/agents/integration/postgres/chat/run/iterate.rs)
uses a scripted Codex connection and a real loopback HTTP worker. A first
case checks the greeting. The same Coordinator then adds an HTTP status
assertion, launches one linked run and stops. Other tests exercise a duplicate
proposal, interruption and restart. No real product or model is contacted.

To run just these tests on an existing **disposable** test database,
set [both test URLs](../backend/storage/README.md#run-the-storage-checks)
first. The tests skip the database work if the runtime URL is missing.

```bash
cargo test --locked -p airstrike-server --lib agents::integration::postgres::chat::run::iterate
```
