# Evidence, verdicts and reporting

The expected matrix exists before any worker runs. Results attach to that
matrix by identity. A missing report cannot make a planned obligation vanish.

Keep each assertion's outcome separate from the source and review status of its
expectation. An inferred requirement can pass or fail before a user has seen
it. Surface provisional judgments and changes in expectations across rounds.
Later approval, correction or removal leaves the original result intact.

## Evidence flow

| Step | Responsibility | Output |
| --- | --- | --- |
| Capture | Core records requests, validation, dispatch, process, ownership and release events | Durable receipts for every attempt |
| Collect | Collectors retrieve required and supplemental evidence from authorized sources | Manifest with checksums, origin, completeness and transfer status |
| Parse | Pinned parsers validate and normalize the payload | Typed observations linked to raw evidence and parser revision |
| Grade | A declared observer, comparator or judge evaluates its assigned question | Measured value or grade with method, calibration status, evidence and uncertainty |
| Decide | Core applies the accepted comparison and aggregation rules | Versioned assertion results and obligation decisions |
| Present | Matrix views, templates and optional Agent analyses consume the decisions | Reports, explanations, reproductions and linked investigations |

Each observation identifies Target, run, assignment, trial, attempt, step,
producer revision, observed time, recording time, schema and source. Include
the relevant subject, actual build, placement, fixture and starting state via
stable references. Use source event identities to deduplicate. Preserve
sequence and causal links independently of clocks on different machines.

Validate the producer, scope, digest, contract and expected cardinality on
ingest. A duplicate ID with different content is an integrity incident.
Quarantine conflicting evidence. Preserve the cause of missing evidence.
A command's exit, collector success, parser outcome, assertion, cleanup and
host restoration each answer different questions.

<a id="check-results"></a>

## Assertion results

| Label | Meaning |
| --- | --- |
| PASS | Valid evidence satisfies the comparison. Label an expected refusal explicitly |
| FAIL | Valid evidence contradicts the comparison |
| ERROR | A worker, framework, observer or evidence failure prevents a valid comparison |
| BLOCKED | A known unmet condition prevented evaluation. Link the cause |
| INCONCLUSIVE | Valid evidence leaves the declared question unresolved, such as a judge abstention or undecided threshold |
| NOT RUN | No attempt yet. Record a terminal reason when aborted or omitted at cutoff |
| RUNNING | Started and awaiting a terminal result |

The [client status lights](CLIENTS.md) summarize these states. Preserve the
exact result and cause even when several states share a color. An observer
error and a failed product assertion must remain distinguishable.

For an interrupted step preserve completed assertions. Classify an interrupted
observation with unusable evidence as ERROR with the interruption reason.
A missed product deadline is FAIL when the declared requirement is a response
within that time and the observer reliably measured its absence. A broken
clock or lost observer is ERROR.

An invalid configuration, NOT APPLICABLE, unspecified behavior, explicit
exclusion and unselected obligation are planning facts. Keep their reasons
visible. A historical NOT APPLICABLE receipt still counts toward the records
accounted for in an imported plan. It supplies no product verdict.

## Summarize without hiding uncertainty

An obligation fails when a required comparison contradicts it. If none
contradicts it, it passes only when all required comparisons are satisfied.
For a [sampled requirement](EVALUATIONS.md), use its declared threshold
comparison and separate hard rules. Individual trials supply that comparison.
Show the distribution, outstanding evidence and any undecided obligations,
even if one failure already determines the decision.

A matrix cell can contain several obligations. Show counts and drill down
to individual results. Keep operational problems alongside the product
decision. Never let a failed transfer overrule an independently established
product failure. An empty selection has no verdict. A scoped pass requires
at least one applicable obligation and a pass on every selected obligation.
Full evaluated coverage requires a known, nonempty scope, no specification
gaps and a decision on every applicable obligation, including failures.

| Metric | Numerator | Denominator |
| --- | --- | --- |
| Selection | Distinct selected obligations | All declared applicable obligations, including exclusions |
| Evaluated coverage | Selected obligations decided PASS or FAIL | Selected applicable obligations |
| Agreement | Decided obligations that passed | Decided obligations |
| Trial completion | Planned trials with usable observations | Planned trials |
| Accounting progress | Planned records with a final disposition | All planned records of the same kind |

State the unit, scope, cutoff and numerator alongside every percentage.
Report unavailable for unknown or zero denominators. Keep gaps alongside
selection since unspecified behavior has no defined obligation count. A
terminal block counts toward progress. Distinguish a blocked obligation from
a direct failure and count its identity only once across shared causes.
Retries add attempt history without multiplying the coverage denominator.

### Replay the openSUSE report

In the [Lurker reference](../SPECS/LURKER.md), 41 passes, one observer
error, 115 blocks and five inapplicable assignments give 162 product
records. Two host operations bring accounting to **164/164**. The 157
applicable product assignments give **41/157 evaluated (26.1%)** and
**41/41 passed among evaluated (100%)**. Label this imported unit as
assignments. There is insufficient evidence to infer counts for every
individual expected behavior. The command exited successfully, but the observer could
not prove process exit. Keep the restoration failure and successful report
transfer visible too.

## Replay, correction and comparison

- **Replay** evaluates the frozen plan and accepted observations with the
  pinned evaluator. It needs neither the Target nor a provider. Recreate
  identical decisions, counts and causes. Rendering timestamps may differ.
- **Reparse or regrade** saves new derived records with distinct versions
  and a reason. A late receipt or adjudication creates a linked revision of
  the assessment. Keep the original report and cutoff accessible.
- **Rerun** exercises the Target again. Link previous observations and
  expose variation across attempts and trials. A later pass never erases a
  failure. Investigate instability without substituting a best result.
- **Compare** aligns logical identities and discloses changes to the
  contract, case, environment, fixture, sampling method, judge or artifact.
  Flag confounded comparisons. Separate added or removed coverage from
  changes on comparable promises.

Reports must link a summary to its cause, evidence and sanitized reproduction
inputs. Preserve a canonical view beside customizable reports. Mark opinions
and suggested remedies as analysis. Enforce the same Target permissions on
exports, attachments, embedded links and chat references as on the source.
