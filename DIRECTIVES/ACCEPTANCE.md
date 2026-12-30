# How to tell whether AirStrike works

These are proposed acceptance experiments for later implementation. They
also give a reviewer a way to challenge the design before writing code.

## A small Target with an exact answer

Use a synthetic document service with two supported platforms, Linux and
macOS. It has an editor and a viewer. An editor can save a change. A viewer
must be refused. In both cases an independent read after reopening must
show the correct bytes. These four configurations each have two obligations.

The inventory contains two dedicated hosts, one per platform. Each can
build and test its own artifact. The Executor supplies a private service,
known document, scoped account and independent reader per assignment. One
parameterized case attempts the save, observes the decision and reopens the
document for comparison. The second observation needs the document identity
and a usable reader. It can proceed after an unexpected decision.

| Configuration | Expected decision | Expected bytes after reopen |
| --- | --- | --- |
| Linux editor | Accept | Changed |
| Linux viewer | Refuse for lack of permission | Original |
| macOS editor | Accept | Changed |
| macOS viewer | Refuse for lack of permission | Original |

The exhaustive plan has one maintained case, four assignments, four ordinary
trials and eight required assertions for eight obligations. Keep build and
cleanup records outside those counts. No AirStrike model call is needed to
exercise or judge this case.

| Injected change from a passing baseline | Expected result |
| --- | --- |
| The Linux viewer gets a success response but no bytes change | Decision FAIL, preservation PASS. Seven of eight obligations pass. All eight evaluated |
| The Linux viewer gets the expected refusal but the bytes change | Decision PASS, preservation FAIL. The response alone misses the defect |
| The macOS host is unavailable through cutoff | Four Linux passes, four blocked obligations, 8/8 selected, 4/8 evaluated and 4/4 passed among evaluated |
| Select Linux only | Four passes, 4/8 selected and 4/4 evaluated in scope. No blocked macOS assertions |
| The observer loses the reopened bytes for one editor | Preserve the decision PASS and give the byte assertion ERROR. Seven of eight evaluated |
| An acknowledgment is lost and a receipt arrives twice | One result per assertion, no duplicate save and no extra trial |
| A later rerun passes after a failure | Preserve both runs, identify changes and show the earlier failure in the comparison |
| Add a third supported platform with the same adapter | Two new assignments and four new obligations from a declaration. No copied case |
| Add an interchangeable Linux host | More possible placements. The same four configurations and eight obligations |
| Select nothing | No product verdict or misleading 100% pass rate |

Vary one thing per row. Recompile an unchanged preview with input rows in
another order. Verify stable keys and digest. Change only the viewer's
expectation and verify an explicit diff on both platforms. A reviewer must
be able to explain that change without opening generated cases.

## Author two Spec Matrices for one Target

Build [Editing](SPEC_MATRIX.md#design-the-table) with two platforms, two
roles and two document states. Build Export with the same two platforms
and three formats. Generate twice. Editing has eight distinct rows and
Export has six. Adding a fourth format to Export adds two rows there and
changes nothing in Editing.

In Editing, start with all applicable operations unticked. Restore applies
only to archived documents. Use a page size of two configurations.

| Edit | Expected result |
| --- | --- |
| Tick the Reopen column | Eight cells ticked across four pages |
| Filter to active documents and tick Save for all matches | Four more ticks. Both viewer rows require refusal and preservation |
| Tick Restore across all configurations | Four more ticks. Four inapplicable cells retain their reasons |
| Untick the entire archived macOS viewer row | Two ticks removed. Fourteen remain |
| Regenerate, reorder parameters and ask the Coordinator to rescan | The same fourteen requirements remain, including the user's two explicit removals |
| Select Linux for a run | The other platform retains its ticks. Only work selected for the run can show a white Not Run light |
| Change a tick after the run starts | The working revision changes. The accepted run keeps its original cells and evidence |

## Manual launch from each client

Use the document service with the Coordinator disconnected. Start the whole
Target with exhaustive coverage and verify four assignments. Save a viewer
Campaign and start it on both platforms for two assignments. Start by Linux
Host for two assignments. Narrow the viewer Campaign to that Host for one.
Editing the Campaign cannot change these runs. Disconnect the pinned Host
and verify the client shows the blocker without moving the test. A Campaign
or Host from a different Target must be rejected.

## Job controls across clients

Start two independent jobs. Stop one on the web, verify the other continues
and resume the first in the TUI without repeating a completed operation. Abort
it from the desktop and send a stale Resume from the web. The Executor
rejects the stale command and accounts for cleanup. Retry after reconciliation.
The original aborted job remains inspectable beside the linked rerun. Repeat
a retry request with the same key and verify only one successor exists.

## Client themes and matrix lights

Exercise all six themes in each of the three clients. Switch while a job
is running, then reopen the client. Verify the selected theme persists,
white remains visible in light themes and the legend works without color.
Check the following cells in the same run.

| Evidence | Expected display |
| --- | --- |
| Queued, then running, then verified refusal | White, then blue, then green with the refusal label |
| Unexpected write allowed while another assertion runs | Red failure and blue activity marker |
| Worker error, missing prerequisite or inconclusive grade | Yellow with the correct distinct reason |
| Nine passed and one blocked | Yellow with both counts and a link to the blocker |
| Outside the selected Campaign | Labeled dash, separate from white unstarted work |

## Inspect evidence from a matrix cell

Open the failed viewer decision from the Spec Matrix's Execution view. Find the case
revision, exact attempt and unexpected response. Follow its log, pause
scrolling and verify the job keeps running. Reconnect and verify no
duplicate lines or silent gaps. After a retry, switch between both logs,
including setup and cleanup. A missing segment must be labeled. A secret
in the fixture log remains redacted in all three clients and exported text.

## Review on demand

Run two rounds without asking the user to review the suite. Include a
mistaken requirement for a specific refusal message and a spurious export
feature. The user chat remains quiet. From another client, start a fresh
Coordinator chat and ask for a summary, a scoped report and an architecture
review. Each answer should use the recorded revisions and evidence. None
should trigger a new run or edit the suite.

Now ask the Coordinator to approve persistence, remove the wording constraint
while retaining the refusal assertion and drop export testing. The next plan
must reflect all three decisions. A rescan must respect them. Earlier runs
must still explain failures under the old wording rule.

## Cross-system acceptance

| Experiment | Observable requirement |
| --- | --- |
| Start a Target and close all clients | Agents infer expectations, create cases, run, refine the suite and run again within granted access. Both plans and the reason for the change survive. Neither run requires user review or posts results to chat |
| Plan the same selected scope directly and in batches | The logical assertions, obligations and counts agree. Partial coverage remains explicit |
| Onboard twice with a conflicting source and a human correction | Keep the correction, cite the conflict, and avoid duplicate operations, cases and resources |
| Use two Targets with the same source and names | Independent revisions, grants, chats, plans and artifacts. Neither gains the other's references |
| Enroll one build host and several test VMs | The Target can use all of them. No hypervisor inventory is required. A different VM on the same hardware can belong to another Target |
| Link a volume to two Hosts in one Target | Both Host pages link to one resource with one capacity total. Reservations made through either Host reduce the same available capacity |
| Edit an expected behavior from a Spec Matrix, then discuss it in chat | Both views resolve the same Target, matrix and rule revision. Earlier results still show their original expectations |
| Pick an unticked cell in a filtered matrix, resize chat and request “Turn on this button in this matrix” | Picking leaves the grid untouched. Confirming changes exactly the named saved cell and starts no model or run. Two simultaneous deliveries with the same key return one receipt |
| Ask about a frozen cell or open a local draft before confirming a chat switch | Read-only questions refer to the saved state. Changes stay blocked. A stale submission cannot modify the next revision or a different Target |
| Race local and SSH enrollment of one host across Targets | Exactly one dedication succeeds. No other Target details leak |
| Lose a worker during an effect and then restart the backend | Block conflicting use, recover the original identity, reject stale effects and preserve unrelated work |
| Edit a shipped parser as an Agent | Only a Target clone changes. Activation affects future plans. Direct core substitution fails even through the API |
| Register two parsers and create three Case Author threads | The dashboards show two implementations of one deterministic role and three instances of one Agent role. An invocation identifies the exact revision or thread used |
| Have a Case Author create a scripted regression, then disconnect the provider | The Case Runner can execute it and the Evaluator can decide it without a Test Driver or Judge |
| Modify a template to omit a failed assertion | Reject a misleading official view. Canonical results and counts remain unchanged |
| Disconnect every Agent provider | A frozen scripted suite still finishes and replays. Agent-dependent work has an explicit reason for its state |
| Disable the preferred model or its high effort | Each client surfaces the mismatch. No silent substitution |
| Ask a Solver to exceed its grant | Record a pending request without the effect. Approval authorizes only the reviewed operation. Denial leaves the resource protected |
| Repeat an incident without new evidence | Stop the loop, preserve a single causal history and allow a separate reviewer to propose future deterministic handling |
| Switch Target while chat streams and a decision is pending | No stale messages or approvals enter the new Target. Replay the same interaction in all three clients |
| Restore protected state into a clean installation | Reconstruct accepted decisions and evidence without including live Target state in either Git repository. Require external reconciliation before new work |

## Two reference suites

**Lurker** tests the deterministic path. Start with the historical assignments
and failure narratives in the [case study](../SPECS/LURKER.md). Map the
S03, V01, V02, V03 and O05 procedures while preserving legacy case keys and
distinct default-selection assertions. Use sanitized synthetic records where
raw evidence is unavailable. Historical reports cannot establish unrecorded
facts. Reproduce the [reader refusal](SPEC_MATRIX.md), the
[NetBSD recovery incident](RECOVERY.md) and the
[openSUSE accounting](RESULTS.md) before considering migration of real work.

**A conversational support product** tests mixed evaluation. Use the
[20-prompt example](EVALUATIONS.md). Verify the same recorded 60 trials
recompute the same decision offline. Simulate a missing ledger receipt,
a plausible but incorrect explanation, an abstaining judge and an extra
unscheduled response. Verify the hard rule, semantic score and evidence
completeness remain independent. Replace a repeatable Agent step with a
script and demonstrate equivalent detection on held-out faults. Keep
adaptive interaction where the script misses a consequential failure.

## Suggested order of proof

1. Establish Target isolation, immutable declarations and offline replay with
   the synthetic service and representative Lurker evidence.
2. Demonstrate live deterministic scheduling on dedicated hosts with real
   interruptions, restoration and audit trails.
3. Compare one assisted onboarding and authoring session with manual review.
   Validate clone activation, provider failure and cross-client continuity.
4. Demonstrate the mixed evaluation and incident review loops on controlled
   examples. Compare added evidence against the deterministic baseline.

This order is a proposed way to expose design errors early. All three
clients and both kinds of Program remain in scope.
