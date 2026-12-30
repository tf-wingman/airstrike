# Investigate a blocked job and improve future runs

Open **Test Execution → Incidents** for one Target. Follow the run and job
IDs to the step, attempt and log. A failed product assertion is a result. Look for an incident
when execution could not finish or the worker might still be holding a resource.

For example, a lookup can fail because the worker could not establish a
connection. An HTTP 503 means a server actually replied. A lost receipt leaves
delivery uncertain. Those three symptoms need different recovery decisions.

## Choose a response

| Evidence | Next step |
| --- | --- |
| A product response contradicts the expected behavior | Read the failed assertion and its evidence in **Results**. The assertion alone never triggers a Solver. |
| A known worker problem prevented a request | Inspect the recorded attempts and any deterministic retries. Review a recurring blocker for a potential procedure. |
| The original work might still be running | Keep the resource quarantined. Confirm the exact Host, session and workspace before release. |
| A significant blocker survives the known procedures | Select **Ask Solver to investigate** or handle it directly as the Target owner. |

Operators and owners can attach observations, investigate, propose a manual
action and request a review. Viewers can read the timeline. Plain-text notes
can contain up to 8 KiB. Keep credentials and private payloads out of notes.

The [CLI](../clients/rust-sdk/README.md) exposes the same controls. Set
`target` and `incident` to the UUIDs you selected. Use the incident revision
you just reviewed for each action. Reopen the record if another decision
or a provider response changed it.

```bash
airstrike incidents "$target"
airstrike incident "$target" "$incident" investigate --revision "$incident_revision"
```

An investigation or review returns the recorded request first. Refresh the
incident for later findings. The timeline stays separate from chat.

## Decide when to call a Solver

**Automatic investigation is off by default.** To opt in, configure a provider
and add `auto_investigate = true` to the Target's existing `[[targets]]` table
in the [server configuration](../backend/server/README.md). Check the
configuration and restart the server. Enable the Solver and choose its model
in **Automation → Agents**. If several Solvers exist, assign the key
`solver` to the one to use. Disabling that instance prevents fallback to another model.

The Executor considers a newly opened incident after a job ends in quarantine
or ends in error or blockage after a failed retry. A single ordinary worker
error remains available for manual investigation. Repeated automated triggers
for the same dispatcher identity, run, Host pair, job state and quarantine
status share a request. Each affected job keeps its own incident.

The controller rechecks Target membership and the current definition. It
can check enrolled Host identity and availability under the operator's grants.
The Solver sees scoped, redacted evidence, including recent attempt receipts
and a sample of up to 16 executor events. An enabled provider can relay this
material to a remote model. See [Agent access](agents.md).

If the sample is incomplete, the Solver can request one additional read.
It must identify an attempt in the affected job's recent receipts. AirStrike
reads up to 16 further executor events for that attempt from PostgreSQL.
The provider cannot select a Target, log source, file path or command.
Worker output streams and artifact bytes stay outside this operation.

AirStrike records the question and evidence before a final model assessment.
An empty, rejected or previously examined page gets no follow-up call.
Both turns share a ten-minute deadline. A changed incident, a changed Target
revision or lost access invalidates pending recommendations. After an
interrupted turn, inspect the recorded delivery status before continuing.
AirStrike does not automatically resubmit an uncertain request. Add a new
observation or a distinct hypothesis when reopening an investigation.

## Decide and verify as the owner

Any intervention beyond those reads requires a manual proposal. Check the
action, expected effect, risks, rollback, verification and affected job. The
owner can approve the exact proposal for 24 hours after it was created.
Changes to the reviewed Target revision or proposal invalidate approval.
Deny stale proposals and ask for fresh ones. Denial keeps the original record.

**Approval records a decision.** It runs no commands, expands no worker
grants and releases no resources. Carry out the approved action through
your authorized operational process. Record the actual result. If the
original problem cleared independently, record how you verified that too.

1. Confirm the original operation ended and verify ownership and cleanup
   on every affected Host. A successful connectivity probe alone cannot
   establish these facts.
2. Choose **Resolve incident** and describe the independent checks. AirStrike
   rechecks the original Host bindings, current grants and live identities
   before releasing a quarantined job. If proof is incomplete, leave it open.
3. Confirm the remaining work can use the original frozen plan. A different
   build, fixture or expected behavior needs a new plan. Historical evidence
   retains the original quarantine and observations.

Only an owner can resolve or dismiss an incident. Dismissal requires a
reason and cannot release quarantined work. A closed incident still accepts
notes and independent review.

## Turn a recurring blocker into a deterministic assertion

Choose **Request incident review**. AirStrike records measurements first.
A separate Incident Reviewer can assess impact, confidence, maintenance
cost, false positives and rollback. It can suggest a concrete case, step
and observable assertion. The reviewer cannot edit the definition.

Matching titles and details within the Target count once per affected run.
The frequency denominator uses terminal runs with the same frozen plan
digest. Blocked dependents and planned obligations count once even when
dependency paths intersect. Other failures can contribute to those blocked
jobs. Matching symptoms alone cannot establish the cause.

For an eligible failed HTTP connection, the **AirStrike** timeline entry
includes an inactive clone of `recovery_procedure`. The controller tests
the exact Executor retry rule against the stored trial and simulated HTTP
200, HTTP 503 and uncertain-delivery controls. This checks eligibility
without sending requests. It cannot predict whether the retry will succeed.

The draft permits one additional attempt for the named case. The Executor
still requires proof that the initial bodyless GET, HEAD or OPTIONS request
failed before delivery. Prior setup, a product response, uncertain effects,
an active recovery procedure, a changed Target revision or an invalid
clone prevents the draft. The timeline explains why.

### Adopt a reviewed draft

1. Check the **AirStrike** entry and the separate reviewer advice. Confirm
   the Target revision and case. Copy the single JSON object from the
   AirStrike entry to `draft.json` in a private directory outside Git.
2. Export the complete [definition](definitions.md) at the Target revision
   shown in that entry. Set `case_key` to the reviewed case key. The commands
   below append one inactive clone and preserve every existing entry.

```bash
umask 077
airstrike definition "$target" --revision "$target_revision" > base.json
jq -e --slurpfile draft draft.json --arg key "$case_key" '
  $draft[0] as $p
  | select(($draft | length) == 1 and $p.kind == "recovery"
      and $p.parent == "recovery_procedure" and $p.active == false
      and ($p.content | fromjson) == {"cases":[$key],"max_retries":1}
      and all(.programs[]; .key != $p.key))
  | .programs += [$p]
' base.json > proposed.json
```

3. Inspect the change before saving. Stop if the command failed or if
   anything besides the intended draft changed. Import replaces the entire
   working definition. A revision conflict requires a new review of the
   current definition.

```bash
airstrike import "$target" proposed.json --revision "$target_revision" \
  --reason "Stage the inactive recovery draft from incident $incident"
```

4. After independent review, activate the clone in **Automation → Programs**.
   Preview a new plan and compare its attempts with the original incident. Disable
   the clone in another revision to roll back. The original run and the
   shipped Program remain intact.
