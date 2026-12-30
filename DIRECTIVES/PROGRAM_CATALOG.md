# AirStrike Program catalog

AirStrike has **18 deterministic Program roles** and **10 probabilistic AI
Agent roles** in this proposed design. The [Program Tree](PROGRAMS.md)
defines supervision and editing rights. This catalog names the work each
role owns and when it runs.

A role describes a job. A Program revision implements it. An invocation
performs it once. For example, a Target can have three parsers for three
formats and run one parser a thousand times. All three implement the
Result Parser role. Several roles can share a Rust process. Agent roles
can have zero or many active threads.

## Deterministic Programs

### AirStrike core

These 13 roles ship with AirStrike. Their implementations change through
AirStrike commits and releases. A Target can supply documented configuration
and request work. It cannot replace the implementation of a core role.

| Program | Invoked by | Responsibility and output |
| --- | --- | --- |
| Access Controller | Backend on each protected request | Check the actor, Target, grants and requested effect. Return an authorization decision and audit record |
| Resource Registrar | Authorized enrollment or refresh request | Verify a host or VM, resolve aliases and probe permitted capabilities. Record identity, health and observations in the inventory |
| Plan Compiler | Coordinator, user or automation | Resolve the matrix, cases, resource requirements and coverage policy. Produce the preview, gaps, dependency graph and frozen plan |
| Test Executor | Authorized run request | Own the run from start through cancellation or completion. Coordinate its workers, track progress and account for every assignment and resource |
| Scheduler | Test Executor as work becomes ready | Resolve dependencies, priorities and wait conditions. Select the next eligible work or explain why it is blocked |
| Resource Allocator | Test Executor for each phase | Match claims to resources, reserve capacity, issue and renew leases, and release verified allocations or quarantine uncertain ones |
| Build Worker | Test Executor when an artifact is required | Build or fetch the pinned Target artifact. Return its platform, digest and build receipt |
| Environment Manager | Test Executor before, between and after trials | Prepare dependencies, fixtures, identities and private workspaces. Return ready handles, reset state between trials and verify cleanup against the baseline |
| Case Runner | Test Executor for a prepared trial | Invoke the selected script or authorized Test Driver. Enforce scope, timeouts and interruption. Return step observations and execution status |
| Recovery Controller | Test Executor after a recoverable interruption or blocker | Reconcile ownership, invoke permitted remedies, verify outcomes and escalate unresolved incidents |
| Evidence Recorder | Backend on receipt of an execution event or evidence item | Check origin, identity and integrity. Deduplicate, preserve original receipts and record conflicting or missing evidence |
| Results Coordinator | Run events, collection requests or replay requests | Match evidence to planned assertions, direct collection and parsing, and assemble assessment and report inputs. Request planned grades during a run. Reuse recorded grades on replay |
| Evaluator | Results Coordinator with a frozen plan and recorded observations | Apply comparisons, thresholds and hard rules. Produce official assertion decisions, obligation outcomes and coverage counts. Replay from recorded inputs offline |

The [Executor](EXECUTION.md) controls when to run. The [Evaluator](RESULTS.md)
decides what the evidence establishes. Neither an Agent nor a customizable
report can substitute its own official verdict.

### Shipped defaults with editable Target clones

AirStrike provides a working default for each of these three roles. Users
and authorized Agents can clone it, change the copy, validate it and select
it for future plans. The original stays available.

| Program | Invoked by | Responsibility and output |
| --- | --- | --- |
| Result Collector | Results Coordinator when evidence is available | Retrieve authorized outputs such as logs, screenshots and test result files. Return a manifest with source, integrity and missing items |
| Result Parser | Results Coordinator for a collected format | Convert source data into typed observations linked to the original bytes. Report invalid or incomplete records |
| Report Renderer | Results Coordinator for a requested or configured report | Apply a template to the canonical assessment. Produce a human-readable report or machine-readable export with scope and evidence links |

The Evidence Recorder captures core receipts even if a custom collector
fails. A template belongs to a renderer revision. Editing the template
changes presentation only.

### Target-authored deterministic Programs

These two roles hold project-specific procedures. Users and authorized
Agents can create and revise them in the Target. A run pins the revision
it uses.

| Program | Invoked by | Responsibility and output |
| --- | --- | --- |
| Scripted Test Case | Case Runner for a scripted scenario | Exercise the Target through prepared interfaces and emit the observations required by the case. Leave resource management to the Executor |
| Recovery Procedure | Recovery Controller when its preconditions and grants hold | Perform a repeatable remedy and return receipts and evidence for independent verification |

A [Test Case](SPEC_MATRIX.md) defines a scenario, expected behaviors and
assertions. A Scripted Test Case implements its programmed operations. An adaptive
scenario can assign selected operations to a Test Driver instead. The core
Case Runner supervises either path.

## Probabilistic AI Agents

Each role uses a [Target-scoped provider thread](AGENT_RUNTIME.md) when
invoked. AirStrike supplies starter instructions. A Target can clone those
instructions, configure the model and reasoning effort per Agent and limit
its grants. Instructions cannot expand authority. The role names below
appear in the Agents dashboard.

| Agent | Invoked by | Responsibility and output |
| --- | --- | --- |
| Coordinator | User instruction or continuation of an authorized testing effort | Direct the Program Tree, maintain the Target's list of Spec Matrices, apply user edits including ticks and unticks, choose useful next rounds and answer requests in chat. Keep routine results in Target history |
| Discovery Agent | Coordinator during onboarding or a rescan | Read the authorized source and infer build, test, environment and access requirements. Populate the working Resource Inventory with sources and gaps |
| Specification Agent | Coordinator when behavior needs definition or revision | Choose parameters, states, atomic operations and expected behaviors for each named matrix. Generate configurations, record expectations and exceptions, and distinguish inferred ticks from user decisions |
| Case Author | Coordinator for new coverage, gaps or maintenance | Map ticked requirements to reusable cases and assertions. Maintain adapters and fixtures. Request validation runs through the Test Executor. Convert repeatable exploratory findings into scripted regressions |
| Program Author | Coordinator for a Target-specific procedure or extension | Create or clone collectors, parsers and renderers. Write recovery procedures. Supply validation examples and a revision diff. Core changes stay in AirStrike development |
| Test Driver | Case Runner when a planned high-impact scenario needs adaptive interaction | Choose the next action from the live response, exercise the Target and return the interaction trace and observable effects |
| Judge | Results Coordinator when a planned assertion needs semantic judgment | Apply a frozen rubric to permitted evidence in a separate context. Return a structured observation, grade or abstention with supporting references |
| Analyst | Coordinator for an investigation or a requested explanation | Interpret evidence, distinguish product changes from test changes and identify gaps, redundancy or design problems. Supply findings for a summary or architecture review |
| Solver of Last Resort | Recovery Controller after applicable deterministic remedies are exhausted or unsafe | Investigate a significant blocker, act within preapproved limits, request approval to go further and record the problem, actions and outcome |
| Incident Reviewer | Coordinator for a review of recorded incidents | Compare frequency, impact and feasibility. Recommend a regression case, a repeatable procedure, a core change or no change. Leave activation to a separate actor |

The Discovery Agent can infer that a project needs a macOS host. Only the
Resource Registrar can verify an actual host. The Program Author can
implement a proposed recovery procedure. Only the Recovery Controller can
invoke it for an incident under the applicable grants.

## Which Programs run in practice?

| Situation | Program selection |
| --- | --- |
| Existing Lurker regression | Compile and execute the scripted case, collect, parse and evaluate. No AirStrike Agent is required during the run |
| Support bot with a verifiable tool action | A script drives the bot and the Evaluator checks the recorded effect. Add a Judge only if a separate, consequential semantic question remains |
| Conversation requiring a changing strategy | A Test Driver adapts to the conversation. Use deterministic final-state assertions wherever possible. Use an independent Judge only when justified |
| Lost worker during cleanup | Recovery Controller reconciles the worker and tries authorized procedures first. A Solver intervenes only if needed. A different Incident Reviewer can later identify a reusable remedy |
| User asks for a report | The Coordinator retrieves the relevant assessment and can request a Report Renderer. It can enlist the Analyst for interpretation. No new test run is necessary |

Use [the evaluation criteria](EVALUATIONS.md) to decide whether Agent
participation improves a test. Use [the recovery rules](RECOVERY.md) to
decide whether intervention is warranted. A passing or failing scripted
case alone triggers neither an AI judgment nor a Solver.
