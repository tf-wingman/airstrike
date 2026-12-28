# From the Spec Matrix to a frozen plan

The matrix is an editable view of typed declarations. A row describes a
subject, a valid configuration and a starting state. A column names an
action or behavior. A cell explains what must happen, which rule says so
and what would count as evidence. Expanding a cell shows the obligations.
Pivoting an axis changes the view without changing what is counted.

## Write a promise once

| Declaration | What to record |
| --- | --- |
| Subject | Stable identity of a feature, component, endpoint or user journey |
| Dimension | Type, permitted values or explicit partitions, units and boundary values |
| Constraint | Which combinations have meaning and why others are invalid |
| Profile | Shared expectations assigned to subjects or configurations |
| Action | Named operation, parameters, preconditions and possible state transitions |
| Behavior | One observable postcondition, side effect or invariant, including how to observe it |
| Applicability rule | Subject, configuration and state predicate, expectation, source and rationale |
| Exception | Explicitly overridden rule, narrower scope, reason and author |
| Fixture | Starting state, creation or retrieval method, version, digest and validation |
| Workflow | Ordered steps with stable occurrence IDs, branches, necessary outputs and witnesses |

Actions describe what to do. Behaviors describe what to prove. For an edit,
distinguish acceptance, immediate visibility, persistence after restart and
isolation from another account. One check for a successful response cannot
stand in for all four.

A valid context can require success, a specific refusal, or another stated
outcome with observable conditions. Mark a meaningless behavior
`not_applicable` with its reason. An unmatched valid context is `unspecified`
and needs a decision. Reject ambiguous matches, invalid values, contradictory
exceptions and unreachable requirements before acceptance. File order and
model confidence cannot settle a conflict.

## Worked example from the Lurker reader

The [case study](../SPECS/LURKER.md) describes an OpenBSD reader for an
existing VeraCrypt/ext4 image. The following is a small human view.

| Initial state | Action | Expected behavior | Required evidence |
| --- | --- | --- | --- |
| Empty destination | Create | Refuse unsupported creation | Intended reason and absence of a newly published object |
| Verified existing image | Open | Allow a read-only session | Identity of the image and native access mode |
| Open session | Read | Return known data | Observed bytes match the independent fixture |
| Open session | Write | Refuse and preserve data | Attempt reached the write, correct refusal and unchanged data |
| Open session | Close | Release this session | Native session identity is gone |

Use two cases. The first has a fresh destination. The second starts from a
verified image supplied by the Executor. A correct creation refusal produces
no image. Making the second case depend on the first would prevent testing the
very use the product supports.

Within the second case, order read before write. Both need the session created
by open. A failed byte comparison need not block close. A failed open blocks
session actions. A wrong credential that prevents opening supplies no evidence
for refusal of a write. A successful forbidden write fails even if cleanup
restores the original image. Executor cleanup must still run after a failed
product close.

## Maintain cases at scenario granularity

A Test Case is a versioned Target definition. An authoring Agent takes
working obligations and the coverage gaps as input. It first looks for
a suitable existing case, reusable action implementation, observer or fixture.
Show the proposed change in coverage and resource demand. Prefer one
parameterized case to copies per environment.

Each case identifies its applicable configurations, starting fixture, ordered
steps, necessary states or outputs, adapters, observations, time limits,
declared effects, resource requirements and obligation mappings. Express
repetition and concurrency explicitly with finite bounds. Express setup as
requirements for the Executor. If installation itself is under test, the
case exercises installation through a granted interface in a prepared
environment. The Executor still owns isolation and restoration.

Each check links to its step occurrence, comparator and one or more obligations.
Each obligation names the checks jointly required to establish it. Resolve
alternative implementations in planning. Never choose the most favorable
result afterward. A shared observation can support multiple comparisons.
Attach invariants wherever applicable and require any needed witness. Proving
that a second session survives requires a real second session.

## Decide what to cover

1. Define the finite review scope. Partition unbounded domains and include
   important boundaries. Generate valid contexts after constraints. Show
   rejected combinations and the rules responsible.
2. Resolve expectations and expand obligations **before** looking at available
   hosts or cases. Report unspecified contexts and inapplicable behaviors
   separately. Show promises lacking an implementation or fixture.
3. Apply the requested policies. Support exhaustive, boundary, interaction,
   change-based, risk-based and regression selections. Combine by union and
   record each selection reason. Keep explicit exclusions with reasons,
   author and date separate from ordinary unselected work.
4. Expand required prerequisites and witnesses. Expose any extra work and
   resource demand. A dependency conflicting with an exclusion needs resolution.
   Reject selected checks with no valid implementation. A well-defined case
   missing a live resource can still be planned and blocked.
5. Estimate placements, peak demand, critical dependencies, elapsed time,
   trials and evidence volume. Identify each high-impact gap requiring an
   Agent and what a deterministic test would miss. If the full matrix is
   too large to enumerate, the Coordinator can select a tractable subset
   for this round. Record its scope, selection reason and any unknown totals.
   Never present a partial run as exhaustive.

For interaction coverage, state the dimensions, strength and feasible tuples.
For three independent Boolean flags, the four rows `000, 011, 101, 110` cover
all four values of every pair, but only four of eight triples. Recompute
coverage after constraints, exclusions and dependency expansion. Report
interactions actually exercised alongside those selected. The method follows
NIST's explanation of combinatorial testing at
https://csrc.nist.gov/Projects/automated-combinatorial-testing-for-software/faqs

## Accept and identify the plan

For a [manual launch](CLIENTS.md), resolve the Target scope, any Campaign
revision and any primary Host constraint together. Freeze the selectors,
resolved membership and placement constraints with the plan. Distinguish
configurations intentionally outside the selected Host's platform from
selected work blocked by a missing runtime prerequisite. Changing the Host
constraint or scope requires a new plan.

A preview compares working revisions with the previous plan. Group added,
changed, removed and uncovered obligations by shared cause. Highlight changed
expectations, weaker checks, new privileges, increased demand and loss of a
previous regression case. A Coordinator can accept a valid plan automatically.
If working revisions change before dispatch authorization, regenerate the
preview against the new revisions. An open preview screen is never required.

Freeze the Target source, declaration revisions, coverage algorithm and seed,
logical mappings, case and Program revisions, fixture identities, resource
predicates, deadlines, build recipe, evidence requirements, evaluation rules
and stopping conditions. If the artifact exists, pin its digest. Otherwise freeze the
recipe and inputs, then attach a verified build receipt and digest before any
dependent case starts. Record actual placements and observations separately.

- Give each obligation a stable Target-local key using subject, configuration,
  state and behavior identities. Use stable action occurrences where distinct
  uses matter. Renaming a label cannot change the key.
- Give each planned check a logical key including case, configuration, step
  occurrence and comparison identity. Preserve one identity across matrix
  views. Keep the mapping to obligations explicit.
- Hash canonical content separately from those keys. Changing a comparator
  changes its revision and digest. The diff should show a changed expectation
  on the same promise. Splitting a promise creates linked successors.
- Order input sets canonically and record compiler version and randomness.
  The same frozen inputs yield the same logical plan and content digest.
  Run IDs, timestamps and observed worker order stay outside that digest.

Generated assignments are reproducible outputs. Preserve the accepted
manifest even if a later compiler would generate a different one. A new
selection, changed rule or additional trial requires a new plan unless that
choice was explicitly bounded in the original protocol.
