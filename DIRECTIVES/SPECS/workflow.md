# Workflow and handoffs

## One project, successive assignments

A project identifies the product and the scope the user permits. An assessment records what AirStrike found in a specific snapshot. A plan records what the team intends to verify. A run records what happened on a specific build.

```text
Product assessment       Existing test inventory
                  \     /
           Scope and method selection
                      |
             Test description (revision R)
               /                      \
     Human review                Implementation
           |                           |
     Accept revision R           Execute and report
           |                           |
           +---- Match revision R -----+
                          |
             Evidence eligible for review
                of a release decision
```

Review and implementation can proceed in parallel. The review decision controls the use of evidence for release. A user can inspect draft results before acceptance.

## What each round must deliver

| Round | Read | Write | Finish when |
| --- | --- | --- | --- |
| 1. Understand the product | Target, permitted sources, documentation, build and environment | Inventory of operations, product assessment, evidence and unanswered questions | Each discovered surface is examined or listed as a gap. |
| 2. Inspect existing testing | Test locations, runner configuration, fixtures, CI and available results | Existing tests, implementation methods, assertions, limits and availability | Each identified suite has an evidence status. |
| 3. Decide scope | Both inventories, assessment, method catalogs, constraints and budget | Scope by behavior, required observations, priorities, exclusions, methods and reasons | Every discovered operation has a decision or an explicit gap. |
| 4. Describe tests | Selected behaviors, evidence, method rules and open decisions | Named suites, cases, variants, checks, setup and cleanup | Each required observation has a check or an identified missing specification. |
| 5. Implement | A fixed case revision, permitted test workspace and native runner | Reused or new tests, mapping to checks, fixtures, command, parser and report profile | Bindings identify collected tests or manual checks. Missing bindings remain visible. |
| 6. Execute and report | Selected variants, test revision, target build, profile and limits | Attempts, evidence, verdicts, report and test log | Every selected item has a recorded outcome, including interruptions. |
| 7. Maintain | Evidence, change history and new product revision | Diagnosis, proposed repairs and affected records | Each issue has evidence, a proposed next action or an explicit unknown. |

Rounds 1 and 2 can run independently. Assess the product without treating the existing suite as the complete list of requirements. Combine the two records in round 3. If test access is withheld, preserve the unknown and continue planning.

## Handoff rules

- Record the input versions, work item, allowed actions, budget, output format and stop condition. Save each validated stage result. Record human acceptance of a design separately. A new agent must be able to continue without earlier chat messages.
- Divide large products by public operation or component that owns the state. Give a cross-component task one owner for the final observation. Track unexamined items when a budget ends.
- A worker submits a result for its assigned input revision. Validate its structure, evidence references and permissions before saving. If the inputs changed, keep the old result separate and reassign affected work.
- A stage can finish with gaps. A gap cannot satisfy a requirement. Continue independent work when one item is blocked.
- Save a completed result before delivering it to the next stage. Retrying delivery must not repeat the work. If an external effect is uncertain, reconcile it before retrying.

## Record a scope decision

An **obligation** is a behavior the project needs to verify. Identify the operation, actor, relevant variant, initial state, event and observation point. Use stable operation IDs from product symbols, routes or catalog entries. Map aliases explicitly. Compare expected and prohibited effects separately from the identity. If two sources disagree on the expected effect, display one conflict.

| Decision | Record |
| --- | --- |
| Include | Required or optional, risk, check, method, boundary and run trigger |
| Exclude | Reason and evidence that the behavior is outside scope |
| Defer | What remains unverified and what event should activate the work |
| Needs decision | Conflicting evidence or the question that prevents a reliable expectation |

A suite edit changes the grouping or content of tests. Only a new scope decision can remove a required obligation from a future plan. Preserve the previous plan.

Prefer an existing test when it checks the same effect at the right time. If an upstream test lacks an observation, add the missing check in the product test repository. Write a new test when the failure needs a different boundary or setup.

## Select work under a budget

1. Preserve required checks from product policy, the affected contracts and known regressions. Include a refused action when a refusal protects state or access.
2. Choose the least costly boundary that can reveal the failure. Use a real component when its timing, persistence, identity or compatibility is the subject of the check.
3. Reserve resources for required work and cleanup. Report a shortfall if a required check cannot fit. Never lower its priority silently.
4. Order optional checks by consequence, direct impact, additional behaviors covered, measured cost and stable ID. Use the same saved cost data on replay. Mark estimates and unknown costs.
5. Store the selected IDs, reasons, omissions, limits and stopping conditions. Distinguish elapsed time, total runner time and agent cost. Stop when the selected checks finish or a limit applies.

A **pull request** proposes a change for merge. A timer starts the **nightly run** once each night, even if no pull request is open. A **release run** checks the exact candidate for distribution. **Manual** means a person must act or judge an outcome. Store this requirement separately from the run trigger. Use only the triggers configured for the project.

## Maintain the plan

Trace a change through the affected operation, callers, shared fixtures, methods and tests. If the dependency map is incomplete, widen review to the owning component and disclose the uncertainty. Preserve unrelated results at their original revisions.

Classify a problem as a product defect, test defect, environment limitation, specification error or insufficient evidence. An agent may propose an expectation change. Never change the expected result to clear a failure.
