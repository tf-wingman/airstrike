# Recovery and learning from incidents

An incident is a condition requiring intervention. It may block many cases.
Record one incident with links to the affected work. A valid product failure
already answers a test question. It does not, by itself, call for a Solver.

## Escalation path

1. The [Executor](EXECUTION.md) protects the affected resources, persists the
   original observations and attempts applicable deterministic recovery.
   Each procedure declares prerequisites, repeat safety, an exit condition
   and how to verify the outcome. Record why a procedure did not apply.
2. If a significant blocker remains, the recovery controller opens or updates
   an incident. Group by Target, failure signature, affected resource and
   causal chain. Count distinct affected obligations and show what can still
   run. Related symptoms need evidence before being merged.
3. Escalate to a Solver of Last Resort when the known procedures have failed,
   are unsafe or cannot address the issue, and investigation could unblock
   important work. Route directly to a person when no Agent has the required
   access, provider connectivity or ability to help.
4. The Solver reads the incident, proposes a hypothesis and requests the
   next useful observation or operation. A deterministic controller enforces
   authorization. The Solver may act within preapproved recovery limits.
   Going further requires explicit approval.
5. Independently verify the postcondition. Resume only work whose frozen
   assumptions still hold. A changed build, fixture meaning or expectation
   requires a new plan. If proof is unavailable, keep resources quarantined
   and hand the incident to the owner.
6. Record the outcome even when the Solver fails, times out, is interrupted
   or receives a denial. Restoring service, explaining a cause and preventing
   recurrence are separate outcomes.

## Authority and stopping conditions

Preapproval specifies the Target, affected resource classes, permitted tools,
operation parameters, privileges, validity, required ownership evidence and
verification procedure. Narrow it further to the incident and the current
resource generation. A lease permits only its defined operation.

| Situation | Response |
| --- | --- |
| Recollect a known receipt or inspect a process identity under a grant | Proceed and log the observation |
| Restart an owned disposable helper explicitly covered by recovery policy | Recheck identity, execute via the controller and verify the result |
| A broader action could help | Show the requested change, reason, consequences, rollback, affected work and expiry to an authorized reviewer |
| Approval denied, expired or invalidated by drift | Do not proceed. Record the reason and offer remaining safe options |
| Resource ownership uncertain on a verified Target host | Permit only authorized read-only reconciliation. Block mutation and release until ownership is proven |
| Host identity uncertain, another Target involved or a core policy would be bypassed | Block the action. Approval cannot override these boundaries |

A grant covers the reviewed request and its digest. New scope needs a new
decision. No permanent privilege inheritance. The Solver cannot approve
itself, alter the original result, edit a live plan, install a core patch or
delegate to another Solver to evade a stop.

Track attempts and hypotheses across reconnects, successor threads and
linked retries. Stop a repeated action when the preconditions and evidence
are unchanged. Each additional action must test a distinct hypothesis or
respond to new evidence. Escalate when safe options run out, a declared
recovery deadline is reached or human approval is needed. The reviewer
can authorize further investigation on new grounds. A long investigation
with new evidence is legitimate.

## Incident record

The controller writes an append-only timeline. The Solver supplies a concise
case note with links to the timeline. Include symptoms, version and environment,
first failure, causal links, affected assertions, ownership evidence, procedures
tried, reasoning for proposed actions, decisions and approvers, actual effects,
verification, unresolved risks and a reproducible remedy if known. Separate
observations, hypotheses and confirmed causes. Redact protected data.

## Turn recurring work into deterministic behavior

A separate incident review Agent groups related records within one Target.
Show frequency per comparable opportunity, distinct affected runs, duration
of blockage, severity, confidence in the cause, feasibility of detection and
repair, false-positive risk and expected maintenance. One severe event may
justify action. Many blocked cases from one outage are still one occurrence.

| Finding | Proposed change |
| --- | --- |
| A missing product guarantee or ambiguous outcome | Request a decision on the Spec Matrix |
| An uncovered, reproducible defect | Reduce it to a regression fixture and case or extend a shared case |
| An unreliable observer or parser | Update a Target revision or clone a shipped extension and test it |
| A repeated safe recovery with a verifiable precondition | Propose a deterministic recovery procedure behind the existing grant checks |
| A scheduler or core safety defect | Produce a sanitized engineering proposal for an AirStrike commit and release |
| Rare event without a reliable discriminator | Keep the evidence and explain why automation would be unsafe |

Replay the proposal against original incidents, healthy controls and near
misses. Show scope and side effects. Require independent activation, preserve
rollback and track recurrence on later runs. The review Agent never promotes
its own suggestion. Shared core work goes through the repository's release
process. Private Target records stay outside it.

## Worked incident

In the [NetBSD example](../SPECS/LURKER.md), removal returned `EBUSY`.
A later cleanup command failed validation before dispatch. Preserve the
product contradiction and open a distinct cleanup incident for the 34
blocked assignments. The Solver can inspect the validation receipt and
request an approved close only after proving the session identity. A
verified release can unblock safe work. It cannot decide whether open-file
removal should have been supported. The reviewer can propose a regression
for cleanup argument validation and separately request a product decision.
