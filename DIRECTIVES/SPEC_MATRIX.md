# From Spec Matrices to a frozen plan

## Build the list of matrices

Start with the product. A person or the Coordinator can inspect its
interfaces, documentation, source and existing tests. Identify a capability
or journey, name its **Spec Matrix** and describe what it covers. Record
sources and mark inferred requirements. People can create and edit the
list manually, ask the Coordinator in chat or combine both approaches.

Each matrix owns its column order, parameters, value sets, constraints and
requirements. Reuse a Target's parameters, operations and expected behaviors by reference.
For example, Editing might use Platform, Role and Document state. Export
could reuse Platform and add Format and Page size. A change to Export's
allowed formats leaves Editing alone. Preview the affected matrices before
changing a shared definition.

## Design the table

Add one leading column per parameter in the order a reviewer chooses.
Add atomic Operation or Expected Behavior columns to the right. An operation can group
several expected behaviors. Expand it to review or change individual
requirements. A matrix without varying parameters has one base configuration.

Here are four sample rows from a document editor's **Editing** matrix.

| Platform | Role | Document state | Save | Reopen | Restore |
| --- | --- | --- | :---: | :---: | :---: |
| Linux | Editor | Active | ☑ | ☑ | — |
| Linux | Viewer | Active | ☑ | ☑ | — |
| macOS | Editor | Archived | ☐ | ☑ | ☑ |
| macOS | Viewer | Archived | ☐ | ☑ | ☐ |

Both active rows require Save. An editor's change must persist. A viewer's
attempt must be refused and the original bytes preserved. Restore applies
only to archived documents. The unticked cells leave applicable operations
outside this matrix's requested coverage.

<a id="generate-variants"></a>

## Generate configurations

1. Choose all shared values or a subset for each parameter. Changing
   those selections, including **Use all values**, immediately previews the
   resulting rows. **Pick rows** and **Add configuration** let a person or Agent
   keep a handpicked list instead. Opening an existing table preserves
   that list until the author requests generation or changes the selection.
2. Two platforms × two roles × two document states give eight candidate
   rows. A matrix may declare profiles under **Supported combinations**.
   A row must satisfy every condition in at least one profile. Overlapping
   profiles contribute each row once. Without profiles, consider all
   combinations. Apply shared invalidity rules in either case. A missing
   Host can block execution of a valid row. Keep that row in the matrix.
3. Merge by stable parameter and value identities within the matrix.
   Generating twice, sorting columns or renaming a label preserves ticks,
   exceptions and links. Show additions, removals and conflicting decisions
   when parameters change or rows split or merge.
4. Represent all combinations as a Cartesian product. A new configuration
   inherits the selected defaults. Make that consequence visible when
   changing a domain. Preserve prior decisions, including undecided cells.
   Require review before dropping exceptions. Show counts and page through
   large sets without creating a Test Case per row.

### Store rules, resolve cells

The [Rust matrix format](../docs/matrix.md#write-a-compact-matrix) is shared
by human editors, authoring Agents and deterministic Programs. The server
can resolve a configuration by its complete parameter map, or read a window
by position. A position is meaningful only for that revision, ordering and
filter. Use the Target revision, matrix key, complete coordinate and column
key when applying a change.

Keep a decision and an expected behavior as separate properties of one
cell. Changing either leaves the coordinate stable. Adding them as independent
input dimensions would multiply the rows by every decision and outcome.

- Set the common decision once. Override it first for a column and then
  for an individual cell. An explicit undecided state can reopen a decision.
- Apply shared behavior rules unless the column or cell supplies a replacement
  expectation. A cell replacement takes precedence over a column replacement.
  Never match new text against a previous assertion by accident. Until the
  author links applicable assertions, show a gap.
- A tick changes only the decision. Restoring the inherited expectation
  leaves the decision intact. Remove redundant overrides as cells are edited.
  Keep inapplicable cells out of bulk ticks.
- A handpicked table stores just the rows the author chose. Do not serialize
  a page of a product as a handpicked table. Never sample configurations
  implicitly to reduce work.

## Tick and untick requirements

| Specification cell | Meaning |
| --- | --- |
| ☑ Ticked | Require this operation or expected behavior for this configuration. Show the expectation, source, case mappings and any missing evidence or implementation |
| ☐ Unticked | A deliberate decision to leave this cell outside the matrix's scope. Keep the decision on regeneration |
| — Inapplicable | No meaningful operation in this context. Explain the rule and skip the cell during bulk edits |
| ? Undecided | Scope has yet to be defined. Keep the gap visible |

The user and Coordinator can tick or untick one cell, a row, a column or
a filtered selection. A group with some requirements ticked shows a mixed
state. Distinguish the current page from all matching rows. Show the
affected count and skipped cells. Apply the edit to that selection at the
reviewed revision. Extending it to future configurations requires a default rule.
Record who changed what and preserve the previous revision.

Ticking establishes intent even when the expected behavior or Test Case
is missing. Surface the gap for the Specification Agent or Case Author.
Column order does not prescribe a sequence. A case can cover multiple
cells, and several assertions may be needed for one cell. Count a shared
obligation once while retaining links to every matrix that requires it.
Unticking one reference leaves the others intact.

A run selects from the saved requirements. **Run matrix** starts with all
ticked requirements in that matrix, including rows outside the current
view. A row's run control selects its precise parameter values and honors
its Host. Scope to the requested matrix before merging shared obligations.
Filtering a view or narrowing a Campaign leaves the ticks unchanged.
Freeze the selected matrices and their rules with the plan.
[Execution lights](CLIENTS.md#appearance-and-matrix-status-lights)
describe that run's evidence. A white light denotes selected work that
has yet to run. An unticked cell has no verdict.

## Write a promise once

| Declaration | What to record |
| --- | --- |
| Subject | Stable identity of a feature, component, endpoint or user journey |
| Parameter | Type, permitted values or explicit partitions, units and boundary values |
| Constraint | Which combinations have meaning and why others are invalid |
| Profile | Shared expectations assigned to subjects or configurations |
| Operation | Name, inputs, preconditions and possible state transitions |
| Expected Behavior | One observable postcondition, side effect or invariant, including how to observe it |
| Applicability rule | Subject, configuration and state predicate, expectation, source and rationale |
| Exception | Explicitly overridden rule, narrower scope, reason and author |
| Fixture | Starting state, creation or retrieval method, version, digest and validation |
| Workflow | Ordered steps with stable occurrence IDs, branches, necessary outputs and witnesses |

Operations describe what to do. Expected behaviors describe what to prove. For an edit,
distinguish acceptance, immediate visibility, persistence after restart and
isolation from another account. One assertion for a successful response cannot
stand in for all four.

A valid context can require success, a specific refusal, or another stated
outcome with observable conditions. Mark an irrelevant expected behavior
`not_applicable` with its reason. An unmatched valid context is `unspecified`
and needs a decision. Reject ambiguous matches, invalid values, contradictory
exceptions and unreachable requirements before acceptance. File order and
model confidence cannot settle a conflict.

The [OpenBSD reader example](LURKER.md#openbsd-reader) shows how five
requirements on one configuration lead to two cases with different starting states.

## Maintain cases at scenario granularity

A Test Case is a versioned Target definition. An authoring Agent takes
working obligations and the coverage gaps as input. It first looks for
a suitable existing case, reusable operation implementation, observer or fixture.
Show the proposed change in coverage and resource demand. Prefer one
parameterized case to copies per environment.

When asked to update cases, compare the current Target revision to the
last one the author reviewed. Report edits to shared rules and product
defaults once. Include before and after properties for local changes,
and point to reusable steps for review. Signal incomplete change pages.
Unticking a cell cannot alone establish that a shared case is obsolete.
Keep changes to requirements, case authoring and run acceptance separate.

Each case identifies its applicable configurations, starting fixture, ordered
steps, necessary states or outputs, adapters, observations, time limits,
declared effects, resource requirements and obligation mappings. Express
repetition and concurrency explicitly with finite bounds. Express setup as
requirements for the Executor. If installation itself is under test, the
case exercises installation through a granted interface in a prepared
environment. The Executor still owns isolation and restoration.

Each assertion links to its step occurrence, comparator and one or more obligations.
Each obligation names the assertions jointly required to establish it. Resolve
alternative implementations in planning. Never choose the most favorable
result afterward. A shared observation can support multiple comparisons.
Attach invariants wherever applicable and require any needed witness. Proving
that a second session survives requires a real second session.

## Decide what to cover

1. Define the finite review scope. Partition unbounded domains and include
   important boundaries. Generate valid contexts after constraints. Show
   rejected combinations and the rules responsible.
2. Resolve expectations and expand obligations **before** looking at available
   hosts or cases. Report unspecified contexts and inapplicable expected behaviors
   separately. Show promises lacking an implementation or fixture.
3. Apply the requested policies. Support exhaustive, boundary, interaction,
   change-based, risk-based and regression selections. Combine by union and
   record each selection reason. Keep explicit exclusions with reasons,
   author and date separate from ordinary unselected work.
4. Expand required prerequisites and witnesses. Expose any extra work and
   resource demand. A dependency conflicting with an exclusion needs resolution.
   Reject selected assertions with no valid implementation. A well-defined case
   missing a live resource can still be planned and blocked.
5. Estimate placements, peak demand, critical dependencies, elapsed time,
   trials and evidence volume. Identify each high-impact gap requiring an
   Agent and what a deterministic test would miss. If the full matrix is
   too large to enumerate, the Coordinator can select a tractable subset
   for this round. Record its scope, selection reason and any unknown totals.
   Never present a partial run as exhaustive.

For interaction coverage, state the parameters, strength and feasible tuples.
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
expectations, weaker assertions, new privileges, increased demand and loss of a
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
  state and expected behavior identities. Use stable operation occurrences where distinct
  uses matter. Renaming a label cannot change the key.
- Give each planned assertion a logical key including case, configuration, step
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
