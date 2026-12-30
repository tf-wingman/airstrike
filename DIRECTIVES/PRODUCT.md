# What AirStrike tests

AirStrike is a testing framework and execution engine for projects where
agents can produce changes faster than people can review individual tests.
Its primary question is **which promises hold for this version of the
product, under which conditions, and how do we know?**

A reviewer should be able to add a supported environment, reject a mistaken
expectation or investigate a regression without reading a script for every
combination. More generated cases alone do not count as progress.

**Use a deterministic test when it can do the job as well as or better
than an Agent.** An Agent can write a reusable test once and stay out of
every subsequent run. Reserve Agent participation during testing for
high-impact decisions where it materially improves the evidence. Apply
this rule even when the Target itself uses AI. A valuable investigation
can be extensive. Token consumption plays no part in that decision.

## Standing of this specification

These directives describe the proposed product. They do not claim an
implementation exists. They take precedence for new work over the earlier
[product exploration](../SPECS/PRODUCT.md). The
[Lurker case study](../SPECS/LURKER.md) remains evidence and a source of
acceptance examples. No Lurker host, platform or workflow is mandatory for
other projects.

Three decisions update the earlier design.

1. A frozen plan may authorize an Agent to exercise a Target, observe a
   result or grade an answer. A deterministic evaluator applies the declared
   rules to the recorded evidence. Replay makes no new model calls. Repeating
   an experiment may produce a different answer.
2. Agents can maintain Test Cases. Each maintained case expresses a scenario
   with explicit obligations and inputs. The engine generates its assignments
   to combinations. Editing a generated assignment would create a second,
   conflicting source of truth.
3. Agents can start testing and refine their understanding over multiple
   rounds before anyone reviews the details. A person decides when to
   inspect the work and which parts to keep, correct, remove or approve.

## The review surface

A **Target** is one independent project under test. Each Target has its own
owners, sources, revisions, Programs, chats, policies, history and evidence.
Two Targets may even refer to the same source repository without inheriting
each other's decisions.

| What a person reviews | Question it answers | What a change means |
| --- | --- | --- |
| Resources | What can be provided, where, under which constraints and with whose authority? | Changes how work can be placed |
| Spec Matrices | Which operations and expected behaviors matter for each configuration? | Changes the obligations we test |
| Plan preview | Which obligations will this run exercise, what will it require and what will remain unknown? | Changes the scope of an experiment |
| Result Matrix | What held, what broke, what prevented observation and what changed? | Describes evidence for a specific plan and build |

The first two are durable declarations. The last two are computed views with
links back to those declarations. Discovery can find a missing driver. Only
a specification change can withdraw the promise that needs it.

## Define testing scope with Spec Matrices

Each Target owns a list of **named Spec Matrices**. A person or the
Coordinator (Master Agent) studies the product, identifies capabilities
worth testing and creates a table for each. Split capabilities when the
parameters or operations that matter differ. For example, a document editor
could have separate matrices for editing, sharing and export.

1. Choose each table's leading **parameter columns** and allowed values.
   Add **Operation** and **Expected Behavior** columns to the right. Each matrix can
   reuse Target definitions and select its own subset of values.
2. **All combinations** defines a Cartesian product. Keep the parameters,
   defaults and exceptions and derive a page of rows when needed. Use
   **Pick rows** for a deliberately enumerated set.
3. **Tick or untick** a cell, row, column or filtered selection. Each tick
   declares a testing requirement for that configuration. In a product, set
   the expected behavior independently. The same operation can require success
   in one cell and refusal in another. The user and Coordinator can revise
   the same table directly or through chat.
4. The Case Author turns requirements into reusable Test Cases and links
   their assertions back to the cells. Review the same grid in **Specification**
   mode for ticks or **Execution** mode for the status lights of a chosen run.

The [matrix rules](SPEC_MATRIX.md) define generation, exceptions and
coverage. A Campaign chooses which of these requirements to exercise in
a run. A Host supplies resources for the work.

## Start testing and refine the suite

1. A person registers the Target, defines access and starts testing. The
   **Coordinator Agent** directs discovery, case authoring and later rounds.
   It can work while the user is away and the clients are closed.
2. Agents populate a working Resource Inventory and Spec Matrices from the
   project. They can test inferred expectations immediately. Record their
   sources and uncertainties. Leave genuinely unknown behavior as a gap
   and continue with the parts that can run.
3. Authoring Agents write reusable cases. The Coordinator selects coverage
   and starts a run within existing grants. Deterministic Programs validate
   and freeze the plan. No human sign-off is required to start each round.
4. Executors obtain resources, prepare the environment, run the cases and
   verify release. Result Programs store observations and decisions in the
   Target's history. Blockers follow the [recovery process](RECOVERY.md).
5. Agents use the evidence to correct assumptions, consolidate redundant
   cases, remove unnecessary work and exercise newly identified scenarios.
   Record what changed and why. A new round should answer a remaining
   question or test a concrete change. A red result alone is no reason to
   keep rewriting a test.
6. Whenever they choose, users can inspect the clients or ask the Coordinator
   for a report, summary or architecture review. They can update, correct,
   remove or approve details in chat. Results stay in the Target history
   without automatic chat messages or a required review after any round.

## What approval means

A **working revision** is usable immediately. A **user approval** records
that a person endorses a particular detail at a particular revision. A
**frozen plan** records exactly what a run will test. Throughout these
directives, accepting a plan means committing to its inputs for that run.
It carries no implied user approval of the expectations.

A passing result against an Agent's assumption means the observed behavior
matched that assumption. Keep the provenance visible. Approval is optional
and can cover a single rule or a group. A user correction takes precedence
over subsequent inference. Keep earlier results tied to their original rules.
Manual authoring and scripted execution remain available without a provider.

## Units of work and accountability

A person manages **Resources** and **Specifications** through the resource
inventory and **Spec Matrices**. **Test Cases** implement the requirements.
**Runs** holds the execution history. **Results** links verdicts to evidence.
The [field reference](../docs/definitions.md#testing-terms-and-json-fields)
maps the client vocabulary to the existing JSON keys.

| Unit | Identity and purpose |
| --- | --- |
| Host | An enrolled physical or virtual machine where work can run |
| Capability | A named property of a Host that a Test Case can require, such as a particular runtime |
| Fixture | A known starting state or prepared input for a test |
| Spec Matrix | A named table of testing requirements for a capability within one Target |
| Parameter | One variable that can affect the outcome, such as OS or filesystem |
| Configuration | One valid combination of parameter values, shown as a matrix row |
| Requirement | A ticked cell. It can expand into several observable obligations |
| Operation | Something the product can do, such as saving an edit or opening a vault |
| Expected Behavior | One observable promise under stated conditions, such as preserving the original bytes after refusal |
| Obligation | One applicable expected behavior in context. This is what coverage counts |
| Test Case | One schedulable scenario. It may take several steps and establish multiple obligations |
| Campaign | A reusable, named selection of test scope and coverage policy within one Target. Each launch creates a distinct run |
| Assignment | A case bound to a configuration and resource requirements in a plan |
| Job | One assignment in a particular run, with its own control state, trials and attempts |
| Step | An ordered part of a Test Case that exercises or observes the Target |
| Assertion | A comparison between an expected result and evidence. Several assertions may jointly establish an obligation |
| Trial | One planned sample of a scenario. An ordinary scripted case usually has one |
| Attempt | One actual launch or attempted dispatch. Infrastructure retries have distinct identities |
| Program | A unit of work or supervision in AirStrike. The Programs workspace shows deterministic procedures |
| Agent | A Program that uses a model. The Coordinator is the main Agent a person works with in chat |
| Test Executor | The core Program that schedules work and manages resources for a frozen plan |
| Test Run | One execution of an accepted plan, with its own attempts, evidence and decisions |

For example, proving that an edit persists across a restart needs a successful
write, a restart and a read. Scheduling three unrelated operations would lose the
identity of the document. Treat the scenario as one case. Keep separate assertions
so a failed restart does not erase proof that the write succeeded.

## What would demonstrate value

- Adding a supported combination with existing mechanisms takes one declaration.
  The preview shows the exact change in coverage and demand.
- A single bad prerequisite produces one investigation with a count of affected
  obligations. Unrelated work can finish safely.
- A reviewer can distinguish a product change from a changed expectation,
  judge, environment or sampling policy.
- A scripted suite still runs and reports during an agent outage. An AI-heavy
  suite exposes its uncertainty and remaining gaps.
- Repeated incidents reach a stopping condition and leave reusable evidence.
  A failure cannot authorize a loop that edits the expectation until it passes.

Track the number of reviewed declarations and case revisions per new promise,
the fraction of applicable obligations evaluated, time to explain a failure,
and recurrence after a remedy. Establish baselines with real
Targets before setting numerical product goals.
