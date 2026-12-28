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

Two decisions update the earlier design.

1. A frozen plan may authorize an Agent to exercise a Target, observe a
   result or grade an answer. A deterministic evaluator applies the declared
   rules to the recorded evidence. Replay makes no new model calls. Repeating
   an experiment may produce a different answer.
2. Agents can maintain Test Cases. Each maintained case expresses a scenario
   with explicit obligations and inputs. The engine generates its assignments
   to combinations. Editing a generated assignment would create a second,
   conflicting source of truth.

## The review surface

A **Target** is one independent project under test. Each Target has its own
owners, sources, revisions, Programs, chats, policies, history and evidence.
Two Targets may even refer to the same source repository without inheriting
each other's decisions.

| What a person reviews | Question it answers | What a change means |
| --- | --- | --- |
| Resource Inventory | What can be provided, where, under which constraints and with whose authority? | Changes how work can be placed |
| Spec Matrix | Which actions and observable behaviors are promised for each supported condition? | Changes the obligations we test |
| Plan preview | Which obligations will this run exercise, what will it require and what will remain unknown? | Changes the scope of an experiment |
| Result Matrix | What held, what broke, what prevented observation and what changed? | Describes evidence for a specific plan and build |

The first two are durable declarations. The last two are computed views with
links back to those declarations. Discovery can find a missing driver. Only
a specification change can withdraw the promise that needs it.

## From a project to a decision

1. A person registers a source and its access boundary. A supervising Agent
   discusses the project with them and drafts the Resource Inventory and
   Spec Matrix. It cites the revision and source of each
   suggestion. Observed implementation behavior alone cannot define correctness.
2. The reviewer resolves conflicts and accepts a change set. They can leave
   a question open. It will appear as a gap. Manual authoring remains
   available when no agent provider is connected.
3. A case authoring Agent covers accepted obligations with reusable cases.
   It shows what each new case proves, what existing work it reuses and
   which obligations still lack a means of observation.
4. Deterministic Programs compile a preview. A reviewer or delegated policy
   selects coverage, stopping conditions and allowed effects. Acceptance fixes
   the plan.
5. Test Executors obtain resources, build or fetch the Target, prepare the
   environment, run the cases and verify release. A case gets the context
   needed to test one scenario.
6. Result Programs collect observations, parse them and produce reports.
   A reviewer can get from a summary cell to an expected outcome, actual
   observation, evidence and responsible revision.
7. A blocker enters bounded recovery. An unsolved incident can reach a Solver
   of Last Resort. Later review can turn the lesson into a repeatable procedure
   or regression case. An accepted change affects subsequent plans.

## Units of work and accountability

| Unit | Identity and purpose |
| --- | --- |
| Action | A named operation with inputs and preconditions, such as attempting an edit |
| Behavior | One observable promise under stated conditions, such as preserving the original bytes after refusal |
| Obligation | One applicable behavior in context. This is what coverage counts |
| Test Case | One schedulable scenario. It may take several steps and establish multiple obligations |
| Assignment | A case bound to a configuration and resource requirements in a plan |
| Check | One required comparison in the plan. Several checks may jointly establish an obligation |
| Trial | One planned sample of a scenario. An ordinary scripted case usually has one |
| Attempt | One actual launch or attempted dispatch. Infrastructure retries have distinct identities |
| Program | A participant that follows a deterministic procedure or acts through an Agent |
| Run | One execution of an accepted plan, with its own attempts, evidence and decisions |

For example, proving that an edit persists across a restart needs a successful
write, a restart and a read. Scheduling three unrelated actions would lose the
identity of the document. Treat the scenario as one case. Keep separate checks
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
