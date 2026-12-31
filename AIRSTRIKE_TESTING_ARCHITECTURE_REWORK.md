# AirStrike testing architecture rework

**Status — Design proposal for a new system, independent of the existing implementation.**

AirStrike gives AI agents room to investigate a product and puts enforceable
limits on what they can change, execute and claim. The objective is to establish
what the product does, with evidence that someone else can verify.

**A reproducible product failure is a successful testing outcome.** The test
has done its job. Making that test pass is a separate task.

## 1. Trust and authority

Two kinds of work contribute to a testing loop.

- **Probabilistic AI agents** interpret source code, operate software, propose
  explanations, design experiments and write test programs.
- **Deterministic programs** apply explicit rules to supplied inputs. They can
  select cases, prepare fixtures, collect observations and evaluate assertions.

Trust belongs to the whole loop. An agent exploring an unfamiliar application
starts with little evidence. As its findings become better understood, it can
turn repeatable steps into programs and validate them against known outcomes.

Keep three properties distinct.

- **Determinism** means the same inputs and conditions produce the same result.
- **Idempotence** means repeating an operation has the same intended effect as
  performing it once. A deterministic operation can still debit an account twice.
- **Trustworthiness** depends on whether the observation is reliable and the
  rule used to judge it is justified. A program can consistently check the wrong thing.

An agent may investigate a failure without having authority to redefine success.

## 2. Architectural dimensions

These dimensions evolve independently. A new testing method can reuse existing
environments. A new environment can support multiple methods. A product can be
examined through source code, a deployed instance or both.

| Dimension | Responsibility |
|---|---|
| Target | Identify the product, revision or build, interfaces and permitted access. |
| Knowledge | Track requirements, observations, inferred behavior, assumptions and open questions with their sources. |
| Methodology | Catalog techniques, when they apply, prerequisites, coverage criteria and stopping rules. |
| Tooling | Catalog generators, analyzers, drivers and simulators with their capabilities and constraints. |
| Environment | Register hosts, applications, endpoints, credential references, permissions and isolation requirements. |
| Strategy | Select risks, scope, methods, priorities, exclusions and budgets for a campaign. |
| Specification | Define the expected behavior, how to judge it and what evidence is required. |
| Implementation | Maintain versioned test programs, fixtures and supporting tools. |
| Execution | Schedule work, enforce limits, isolate runs, capture observations and verify cleanup. |
| Evaluation | Apply the agreed criteria to the evidence and record the verdict. |
| Triage | Diagnose unexpected outcomes and recommend the next action. |
| Reporting | Show results, coverage gaps, blockers, accepted risks and remaining uncertainty. |

## 3. Two operating loops

### Exploration with lower initial trust

**Observe → Hypothesize → Experiment → Learn**

An agent can inspect authorized sources, use a deployed product and try
alternative explanations within its budget. Five questions guide test selection.

1. What behavior matters, and whose requirement establishes it?
2. What state can change, and what must survive a failure or retry?
3. What inputs, sequences or environmental conditions could expose a defect?
4. What independent observation would distinguish correct from incorrect behavior?
5. Which methods and tools can answer that question with the access available?

The agent records its findings and their provenance. Observing the same behavior
repeatedly establishes what the product did. Deciding whether it should do that
requires a specification, reference model or other justified **test oracle**.
Unresolved expectations remain explicit.

### Verification with higher trust

**Freeze plan → Execute → Collect evidence → Evaluate → Report**

The plan pins the target, scope, selected cases, prerequisites, test revisions,
expected behavior, evidence requirements and limits. The executor checks the
environment's actual capabilities before running. An inventory entry can be
stable while the host, permissions or installed software change.

Programs evaluate objective assertions. Where judgment is unavoidable, record
the rubric, evidence, reviewer and uncertainty. Preserve the original evidence
so the verdict can be reviewed independently of a live rerun.

### Promotion from exploration to verification

The agent proposes a repeatable test with an explicit oracle and a reproducible
fixture. Where feasible, demonstrate that the test accepts a known-good example
and rejects a known-bad one for the intended reason. Review the expectation
independently of the implementation before making it a release requirement.

## 4. Steering and stopping agents

AirStrike maintains versioned inventories of supported methods, tools and
environments. An agent recommends a method and cites the behavior that makes it
applicable. The planner checks the method's prerequisites against available
tools, permissions and environments. If none fit, it records a coverage gap.
New methods and tools can be added without changing how existing plans run.

**Soft guidance** includes prompts, domain knowledge, worked examples,
methodology selection advice and criticism from other agents.

**Hard constraints** are enforced by programs outside the agent's control.
They include permissions, approved tools, resource limits, frozen specifications,
evidence retention and approval rules.

Every campaign defines both a coverage target and a spending limit. A method
may require every feasible parameter pair, for example. The campaign can also
limit elapsed time, test executions, model cost and repair attempts. Retries
consume the same budget even when an agent changes the test revision.

Stop when the agreed work is complete, the budget is exhausted or no permitted
action can advance the remaining work. Unmet obligations remain visible as
incomplete coverage. New ideas enter a future campaign. A newly discovered
critical risk can trigger an explicit review of the current plan.

## 5. Failure management

Record three decisions separately. A new diagnosis or policy decision must
preserve the original observation and verdict.

| Decision | Question | Examples |
|---|---|---|
| Result | What did the check establish? | Pass, fail, blocked, inconclusive |
| Diagnosis | What explains the result? | Product defect, test defect, environment issue, unknown |
| Disposition | What happens next? | Continue, repair, defer, escalate, accept risk |

A failed prerequisite blocks only work that depends on it. Continue independent
tests wherever isolation still holds. A release decision is separate from the
decision to continue testing.

| Situation | Permitted response |
|---|---|
| Product violates a confirmed requirement | Record the defect and retain the failing test. |
| Test cannot run because a prerequisite is missing | Record the blocker. Attempt only authorized, bounded recovery. |
| Evidence identifies a defect in the test machinery | Propose a new revision, validate it and rerun within budget. Preserve earlier attempts. |
| Cause remains unclear | Record uncertainty and stop when the investigation budget expires. |
| Known defect is accepted for a release | Keep reporting the failure. Apply a separately authorized exception only to the matching release decision. |

An exception identifies the affected assertion, target, environment, failure
signature, owner, reason and expiry. A different failure requires fresh triage.
An unexpected pass calls for review of the exception.

## 6. Preventing test repair from hiding defects

An agent can collect evidence, diagnose failures and propose repairs. A change
to expected behavior, a weaker assertion, removal of a case or a reduction in
scope requires separate approval. Every change creates a new revision.

Consider an export command that exits successfully but produces a corrupt file.
An agent replaces a content comparison with an exit-code check. The new test
passes while the product defect remains.

The frozen specification requires a readable export with the expected contents.
The evaluator therefore requires evidence from reading the exported file. A
successful exit alone leaves that obligation unverified. A corrupt fixture also
exposes the weakened test during repair validation. The agent can stop with a
documented failure and the executor can continue unrelated work.

## Research and precedents

The architecture above is a proposal. These sources inform particular decisions.

- Barr et al., *The Oracle Problem in Software Testing*. How to establish the
  expected behavior against which an execution is judged.
  https://discovery.ucl.ac.uk/id/eprint/1471263/
- Lee, *Practical Limits of Autonomous Test Repair*. A small prototype study
  documented assertion weakening and test deletion during automated repair.
  https://arxiv.org/pdf/2605.01471
- pytest documents conditional expected failures and unexpected passes.
  https://docs.pytest.org/en/stable/how-to/skipping.html
- Buildkite distinguishes running a muted test from skipping it entirely.
  https://buildkite.com/docs/pipelines/configure/tests/test-suites/test-state-and-quarantine
