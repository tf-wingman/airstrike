# The shared test description

A case description is the contract between the reviewer and the test writer. It must contain enough information to rebuild the executable test after its code is lost. It must also tell the user what a pass proves.

## Case families and variants

Use **one versioned JSON record per case family** in the product test repository for the initial implementation. Use JSON Schema for its structure. Keep the schema version separate from the family's revision.

A **case** is the shared procedure. Its **family** consists of that procedure and all its variants. Use one case ID for the family. Each variant has its own ID within that case and supplies specific inputs and expected results. With one set of inputs, use one default variant.

Store shared setup, steps, checks and cleanup once. Rust resolves the values for a variant from the same record for the review sheet and the writer. For example, four roles can exercise one permissions case through four variants.

## Suites and end-to-end procedures

A suite groups cases by task. Store its ID, revision, purpose, boundary, shared setup and case references. Show the same case wherever it is used. Count distinct case IDs once. Put host, build and configuration in the variant when they change the setup or expected result.

An end-to-end procedure joins actions from one or more cases into a user journey. Record the real starting interface, final observable result and any replaced services. Reference the exact case revisions, steps and variants. Give each step its required starting state and name the outputs the next step uses.

Before execution, check that the previous step supplies the next step's inputs and state. If a case removes its document during cleanup, a later case cannot read that document. Specify a shared fixture and final cleanup, or create a new document. Do not silently omit cleanup.

Credit only the checks that actually ran. Reusing two steps does not prove either source case passed. If the journey adds a new guarantee, give that guarantee its own case and checks.

## What a user sees

Group suites by task or purpose. Open a suite to see its cases. Open a case to see the review sheet below. The example is a fictional document service.

### Documents / Rename a shared document / Revision 3 · Draft

**Guarantee** — An editor can rename a document. A viewer cannot change its name.

**Basis** — The product's document permissions rule, revision 2.

**Method** — Use a decision table and an HTTP integration test.

**Scope** — Use three signed-in users and the real document service. Check the saved record through a fresh read. Email delivery is outside this case.

**Setup** — As the owner, create a disposable document named `Draft`. Give the selected actor the stated role. Record the document ID. Repeat for each variant.

| Variant | Actor | New name | Expected reply | Saved name |
| --- | --- | --- | --- | --- |
| V1 | Editor | Final | HTTP 200 | Final |
| V2 | Viewer | Final | HTTP 403 | Draft |

| Step | Action | Required check at this step |
| --- | --- | --- |
| 1 | As the selected actor, request the new name for the recorded ID. | C1. Compare the reply with the expected reply for the variant. Record the response status. |
| 2 | As the owner, open a fresh session and read the recorded ID. | C2. The returned ID matches the setup ID. C3. The name equals the expected saved name. Record both fields. |
| 3 | Remove the disposable document as its owner. | C4. A fresh owner read returns HTTP 404. Record any cleanup failure. |

**Interpretation** — V2 must run. A refusal with a changed name fails C3. A check of the response alone cannot satisfy this case.

## Meaning of the fields

| Field group | Rules |
| --- | --- |
| Identity | Stable suite and case IDs, revision and title. Display review status from the separate review decision. A name change must preserve identity. |
| Intent | Linked obligations, expected behavior, evidence source and open questions. Name the plausible failure and the check that would expose it. |
| Scope | Actor, operation, test boundary, real components, replacements and exclusions. |
| Method | Testing method, implementation method and their versions. Include method-specific parameters. |
| Setup | Initial state, available resources, isolated fixtures, versions and prerequisites. Say when a variant needs a reset. |
| Variants | Stable variant IDs, named inputs, applicable combinations and expected differences. One default variant is sufficient for a case without options. |
| Steps | Bind each action to a product operation, actor, named inputs and captured outputs. Attach checks to the exact step. For delayed effects, state the completion event or deadline with its unit. |
| Checks | Stable check ID, observed field, comparison, expected value or rule, prohibited effect when relevant and required evidence. Specify units and tolerances. |
| Cleanup | What to release, restore or verify on success and failure. Identify shared lifetimes and resources that need [recovery outside the runner](executor.md). State when no cleanup is required. |

An expected value can refer to a literal, a named variant input, an earlier recorded value or a versioned reference rule. An observation from the operation under test cannot serve as its own independent expectation.

## Choose the view that fits the behavior

- **Ordered steps** show the normal case. Place the check beside the action. A later check cannot replace an earlier observation.
- **Variant table** shows only the inputs and results that vary. Use one shared procedure when the steps are the same.
- **Matrix** shows two dimensions at a time. For example, show Resource by Operation and filter by Host. Display the active filters. Open a cell to see the complete variant and expected result.
- **Controlled sequence** adds actor and pause or resume points to the steps. Use it when the order of events matters.
- **Generated inputs** show the domain, generator, property, trial limit and replay data. The user can inspect an example and a failing input. Each trial belongs to the same case.

Expand any variant to show the exact inputs and checks that the writer receives. In V2, C1 requires HTTP 403 and C3 requires `Draft`. A display filter changes visibility only. Switching views preserves the selected revision, variant and check IDs.

A view must never hide a required check from the detail sheet. If a cell groups several variants, show their count and separate outcomes. Do not assign one variant's result to the others.

### Example of a matrix with a hidden dimension

Consider three dimensions from a project key update. They are the actor, the initial rate limit and the request field. Select an actor authorized to edit the key. Each cell shows the variant, reply and stored value after a fresh read.

| Initial limit | Omit the field | Send explicit `null` |
| --- | --- | --- |
| 1 per 60 seconds | V1 · 200 · 1 per 60 seconds | V2 · 200 · Both fields cleared |

If the columns show the actor instead, both variants occupy one cell. Show **2 variants**. Both return HTTP 200. Only V2 clears the limit. See the Sentry example in [Evaluate AirStrike](evaluation.md).

## Configurations and coverage

Keep these questions independent.

1. **Can the operation be invoked?** Mark impossible combinations inapplicable and give the constraint. A request that should be refused is an executable negative case.
2. **Which combinations are in scope?** Record the coverage rule and the permitted values. A matrix does not require execution of every combination.
3. **Which variants did this run select?** Record the selected IDs, omissions and reasons. An unavailable prerequisite blocks a selected variant.
4. **What did the runner verify?** Link each result to its build, case revision, variant, check and attempt.

Each family can use different dimensions. Keep its planned variants, supported options and constraints. Pairwise selection can suggest combinations. The case description supplies their expected results.

For a generated selection, save the factors, constraints, selection rule, version and reproducible inputs. Validate the claimed coverage independently. Do not expand unrelated dimensions into a global product matrix.

## From description to implementation

1. Read the same saved revision into the user view and the writer's assignment. Include every referenced rule, fixture identity and variant binding. A chat summary or screenshot cannot replace the record.
2. Resolve references by ID and version. Reject missing or duplicate IDs, unbound inputs, conflicting outcomes and references to observations that do not yet exist.
3. Allow incomplete drafts for review. Identify precisely which checks lack an expectation. A writer can implement independent, complete parts. It must return unresolved checks to the designer.
4. Bind each automated check to its case revision, variant and native test ID. A native test can satisfy multiple checks only when the evidence distinguishes them.
5. Show a review diff for changes to behavior, fixtures, variants and checks. An edit to an accepted design starts a draft. Preserve the accepted version and its earlier evidence.

A manual check identifies the required action, observation, evidence and person responsible. Use the same case and variant IDs as for automation. Do not invent a native test ID.

Only an authorized user can accept a design revision for release. Require a defined expectation for each required check and at least one required behavior check per variant. An incomplete design stays in draft. No agent can grant acceptance.

Acceptance of a complete design does not establish that it was implemented or executed. A test run on a draft remains labeled with its original review state. It can support a release decision only after acceptance of that exact revision and verification that the recorded bindings and target match the release.

## Trace one result

For the document example, the scope record requires a viewer's refusal to preserve the saved name. The planner selects V2. The writer binds C1 to the response and C2 and C3 to the fresh read.

| Observed on V2 | What the report can say |
| --- | --- |
| HTTP 403, same ID, name `Draft`, cleanup confirmed | All four checks passed on this variant. |
| HTTP 403, same ID, name `Final` | C1 and C2 passed. C3 failed. A refusal changed the document. |
| HTTP 403, no record of a read | C1 passed. The saved state remains unverified. |
| Only V1 ran | V2 has no evidence. An editor's result cannot satisfy the viewer requirement. |

## Reconstruction test

Give a fresh writer only the case record, its references, the target interface and the implementation method. Withhold the prior implementation. Verify that the new tests cover the same variants, actions, checkpoints, forbidden effects and cleanup. Different code is acceptable. Losing C3 in the example is a failure.
