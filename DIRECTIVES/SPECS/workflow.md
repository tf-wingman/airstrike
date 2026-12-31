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
     Accept revision R           User or cron starts run
           |                           |
           |                     Execute and report
           |                           |
           +---- Match revision R -----+
                          |
             Evidence eligible for review
                of a release decision
```

By default, after the user starts an assessment, AirStrike proceeds through analysis, scope, case design and implementation. It stops before running tests. The user can change how each agent stage starts in [My Profile](workspace.md).

Review and implementation can proceed in parallel. A user can run a draft and inspect its results. Acceptance of a case revision controls use of its evidence for release. Approving a workflow step never grants release acceptance.

## What each round must deliver

| Round | Read | Write | Finish when |
| --- | --- | --- | --- |
| 1. Understand the product | Target, permitted sources, documentation, build and environment | Inventory of operations, product assessment, evidence and unanswered questions | Each discovered surface is examined or listed as a gap. |
| 2. Inspect existing testing | Test locations, runner configuration, fixtures, CI and available results | Existing tests, implementation methods, assertions, limits and availability | Each identified suite has an evidence status. |
| 3. Decide scope | Both inventories, assessment, method catalogs, constraints and budget | Scope by behavior, required observations, priorities, exclusions, methods and reasons | Every discovered operation has a decision or an explicit gap. |
| 4. Describe tests | Selected behaviors, evidence, method rules and open decisions | Named suites, cases, variants, checks, setup and cleanup | Each required observation has a check or an identified missing specification. |
| 5. Implement | A fixed case revision, permitted test workspace and native runner | Reused or new tests, mapping to checks, fixtures, run profile and product report templates | Bindings identify intended native tests or manual checks. Missing bindings remain visible. |
| 6. Execute and report | Selected variants, test revision, target build, profile and limits | Attempts, evidence, verdicts, report and test log | Every selected item has a recorded outcome, including interruptions. |
| 7. Maintain | Evidence, change history and new product revision | Diagnosis, proposed repairs and affected records | Each issue has evidence, a proposed next action or an explicit unknown. |

Rounds 1 and 2 can run independently. Assess the product without treating the existing suite as the complete list of requirements. Combine the two records in round 3. If test access is withheld, preserve the unknown and continue planning.

## Handoff rules

- Record the input versions, work item, allowed actions, budget, output format and stop condition. Save each validated stage result. Record human acceptance of a design separately. A new agent must be able to continue without earlier chat messages.
- Divide large products by public operation or component that owns the state. Give a cross-component task one owner for the final observation. Track unexamined items when a budget ends.
- A worker submits a result for its assigned input revision. Validate its structure, evidence references and permissions before saving. If the inputs changed, keep the old result separate and reassign affected work.
- A stage can finish with gaps. A gap cannot satisfy a requirement. Continue independent work when one item is blocked.
- Save a completed result before delivering it to the next stage. Retrying delivery must not repeat the work. If an external effect is uncertain, check the destination before retrying. If the outcome is unknowable and repeating the action can duplicate the effect, stop that item for review.

## Record a scope decision

An **obligation** is a behavior the project needs to verify. Identify the operation, actor, relevant variant, initial state, event and observation point. Use stable operation IDs from product symbols, routes or catalog entries. Map aliases explicitly. Compare expected and prohibited effects separately from the identity. If two sources disagree on the expected effect, display one conflict.

| Decision | Record |
| --- | --- |
| Include | Required or optional, risk, check, method, boundary and intended use |
| Exclude | Reason and evidence that the behavior is outside scope |
| Defer | What remains unverified and what event should activate the work |
| Needs decision | Conflicting evidence or the question that prevents a reliable expectation |

A suite edit changes the grouping or content of tests. Only a new scope decision can remove a required obligation from a future plan. Preserve the previous plan.

Prefer an existing test when it checks the same effect at the right time. If an upstream test lacks an observation, add the missing check in the product test repository. Write a new test when the failure needs a different boundary or setup.

## Select work under a budget

The planner proposes the obligations, priority and reasons. The backend applies the recorded rules. Build the complete candidate list before applying cost limits. Merge overlapping checks only when their conditions, observation points, expected and prohibited effects all match. Preserve all source references.

1. Preserve required checks from product policy, the affected contracts and known regressions. Include a refused action when a refusal protects state or access.
2. Choose the least costly boundary that can reveal the failure. Use a real component when its timing, persistence, identity or compatibility is the subject of the check.
3. Reserve resources for required work and cleanup. Report a shortfall if a required check cannot fit. Never lower its priority silently.
4. For optional work, take higher consequence first, then direct impact, then more uncovered obligations, then lower cost, then stable ID in ascending order. Use the project's recorded priority order and cost unit. Mark estimates. Keep unpriced work visible and use an explicit allowance before scheduling it.
5. Store the selected IDs, reasons, omissions, limits and stopping conditions. Distinguish elapsed time, total runner time and agent cost. Stop when the selected checks finish or a limit applies.

## Start a test run

Only two actions can start a test run. A user selects **Run now**, or a cron schedule enabled by a user becomes due. Agents cannot start runs or manage schedules. Saving a draft, approving a workflow stage, opening a pull request and merging code never start a run by themselves.

The [campaign executor](executor.md) supervises the selected runners and manages recovery. A pause, resume or retry stays within the run's original selection. Changing the build or tests requires a new run.

A **cron schedule** tells AirStrike when to repeat a selected run. For example, `0 2 * * *` means every day at 02:00 in the selected time zone. A nightly run is one use of this feature. There are no initial schedules.

A manual start can run fully automated tests. A **manual check** requires a person to perform an action or judge a result, regardless of how the run started.

## Choose the purpose of a run

A deferred check needs a reason, owner and condition for reconsideration. Choose the scope for each run independently of its start time.

| Purpose | Typical work |
| --- | --- |
| Pull request (PR) | Test the proposed change, required checks, previous failures and affected consumers. Include new tests without execution history. |
| Merge | Test the combined revision. Expand checks where changes share an interface or fixture. |
| Broader coverage | Rotate platforms or run longer sequences and generated inputs that exceed the PR budget. |
| Release | Verify the actual candidate package, supported upgrade paths and required variants. List missing evidence. |

## Maintain the plan

Trace a change through the affected operation, callers, shared fixtures, methods and tests. If the dependency map is incomplete, widen review to the owning component and disclose the uncertainty. Preserve unrelated results at their original revisions.

Compare focused and broader selections on the same revision when both are available. Record failures the focused selection missed. Trace each miss to a missing operation, wrong dependency, unsupported exclusion or budget choice. Correct the responsible rule or inventory.

A temporary exclusion for an unreliable test needs an owner, reason, repair reference and return condition. Keep the first failure and show the coverage gap until the check returns. Distinguish the branches that need a fix from the branches that can run its reproducer.

Classify a problem as a product defect, test defect, environment limitation, specification error or insufficient evidence. An agent may propose an expectation change. Never change the expected result to clear a failure.
