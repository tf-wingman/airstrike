# Airstrike

**Product specification · Proposed design**

Airstrike is a testing framework and execution engine for teams where people
and AI agents develop software together. A team describes a behavior once,
declares where it applies and chooses how thoroughly to exercise it. Airstrike
generates an execution plan and reports which promises held, which failed and
which remain unverified.

The unit of maintenance is a **behavioral promise**. The unit of execution is
a generated instance of a workflow. The unit of reporting is a promise under
specific conditions. A single execution can establish several promises. One
promise can require evidence from several executions.

[Model](#the-specification-model) ·
[Workflows](#workflows-dependencies-and-independence) ·
[Coverage](#coverage-and-compilation) ·
[Execution](#execution-and-resource-ownership) ·
[Reporting](#evidence-verdicts-and-reporting) ·
[Buttons](#buttons-in-a-web-application) ·
[Acceptance](#how-to-evaluate-the-design)

The [Lurker case study](LURKER.md) applies this design to an existing test
suite and examines two failures that shaped the reporting model.

## Why this product exists

Generating another test is cheap. Knowing what a growing suite proves, finding
gaps and keeping thousands of variants consistent are expensive. An agent that
patches each failing variant separately can introduce a new maintenance burden
with every fix. A flat list also makes one broken prerequisite look like
hundreds of unrelated failures.

Airstrike aims to make maintenance grow with the number of distinct behaviors,
rules and platform differences. The number of executions can grow much faster.
When all the underlying mechanisms already exist, adding a supported
combination should take one declaration. Strengthening a shared guarantee
should take one rule change.

## The user experience

1. **Describe** a user journey and the guarantees that matter. Give reusable
   behaviors stable names.
2. **Declare** the relevant dimensions, supported combinations, expected
   outcomes and exceptions. Assign profiles to concrete subjects.
3. **Preview** the coverage matrix before running anything. Review gaps,
   dependencies, exclusions, resource needs and the difference from the
   previous plan.
4. **Run** the chosen coverage policy. Follow progress, pause new work, stop
   safely or collect results after an interruption.
5. **Inspect** the same matrix with results. Expand a cell to see its
   expectation, observation, dependencies, evidence and reproduction inputs.
6. **Improve** the shared specification, product, adapter or coverage policy.
   Review the resulting change in coverage before accepting it.

People can stay at the level of journeys and matrices. Agents can inspect every
generated instance and the evidence behind it. Both views use the same stable
identities and verdicts.

## Architecture

```text
Product behavior + support rules + coverage policy + target inventory
                                │
                       Deterministic compiler
                                │
                 Frozen plan and expected matrix
                                │
                    Scheduler and executor
                                │
                  Reusable domain adapters
                                │
                  Observations and evidence
                                │
                   Deterministic evaluator
                                │
                  Results and matrix projection
                      ┌─────────┴─────────┐
                Human overview      Agent investigation
```

The specification defines what must hold. Adapters implement actions and
observations. The compiler determines which checks exist. The scheduler
determines when they can run. The evaluator applies frozen comparison rules.
The reporter projects those results into different views without reinterpreting
the evidence.

### Human, agent and engine responsibilities

| Work | Responsibility |
| --- | --- |
| Define user journeys, support promises and acceptable risk | Product owners decide. Agents propose rules, identify ambiguity and expose missing combinations. |
| Implement actions, observers, fixtures and platform adapters | Engineering agents and developers maintain reusable implementations and tests for them. |
| Expand variants and assign checks to cells | The compiler resolves declarations and records the mapping before execution. |
| Schedule, execute, compare, recover and publish | Deterministic software follows the frozen plan and records observations. |
| Investigate failures and improve coverage | Agents trace causes, reproduce failures and propose changes. Reviewers decide which changes belong in the product or specification. |

An agent can write the compiler, an adapter or the reporting tool. No model
call, prose interpretation or operator judgment participates in executing an
accepted plan or producing its official verdict. Agent diagnoses remain separate from
recorded facts. A proposed fix cannot change an expectation in an active run.

## The specification model

| Concept | Meaning | Example |
| --- | --- | --- |
| Subject | The thing under test | A storage implementation or a particular button |
| Dimension | A typed variable with a declared domain | OS, filesystem, size, theme |
| Configuration | One valid assignment of dimension values | A particular OS, storage method and filesystem |
| Constraint | A rule about which combinations make sense | A directory uses a backing filesystem, a file vault contains an inner filesystem |
| Capability profile | Reusable expectations assigned to subjects or configurations | Writable, import only, destructive button |
| State | A condition that changes what an action should do | Closed, mounted, busy, disabled |
| Action | An operation with inputs, preconditions and observable effects | Create, open, click |
| Workflow | An ordered or branching set of actions starting from a defined state | Create, use, close and reopen |
| Invariant | A guarantee applied wherever its conditions hold | A failed open leaves no new mount |
| Fixture | A controlled starting point with known identity and contents | An empty destination or a verified existing image |
| Adapter | A reusable implementation for a domain or platform | Native mount observer or browser driver |

Dimensions describe conditions. Actions describe what happens over time.
Actions can appear as matrix columns, but a list of action flags alone cannot
describe order, state changes, repeated opens or competing actors.

The design combines model-based testing for transitions, combinatorial testing
for configurations and property-based testing for shared invariants. A team can
adopt them incrementally.

### Capability expectations

| Expectation | Required treatment |
| --- | --- |
| `allow` | Execute the action and verify the promised result and side effects. |
| `refuse` | Attempt the action, verify the intended reason for refusal and prove the protected state was preserved. |
| `not_applicable` | No meaningful action exists in this context. Record why. |
| `unspecified` | The product has made no decision. Surface a specification gap and prevent a complete coverage claim for that scope. |

An invalid combination, an expected refusal, a deliberate exclusion, an
unselected check and a missing runtime prerequisite have different meanings.
Preserve those distinctions throughout planning and reporting.

The support declaration is independent of discovery. A missing driver on a
host can block a required write test. It cannot silently change a writable
product promise into an import-only promise. An unexpected write success on a
read-only import is a failure. A bad password that prevents the write from
being attempted supplies no evidence about write protection.

### A small declarative language

Start with a typed data model in the implementation language. Introduce a
dedicated syntax as the concepts stabilize. The YAML examples here illustrate
semantics. They do not prescribe a parser or a file format.

```yaml
dimensions:
  platform: [alpha, beta]
  method: [native, portable]
  filesystem: [format_a, format_b]

profiles:
  writable:    {create: allow, open: allow, read: allow, write: allow, close: allow}
  import_only: {create: refuse, open: allow, read: allow, write: refuse, close: allow}

support:
  - match: {platform: alpha, method: [native, portable], filesystem: [format_a, format_b]}
    profile: writable
  - match: {platform: beta, method: portable, filesystem: format_a}
    profile: import_only
```

With no further constraints, this example describes eight candidate
configurations. Four are writable, one allows imports and three are
unspecified. The preview shows all three gaps.

Expand only combinations admitted by the domain constraints. Within that
domain, unmatched configurations remain visible as gaps. Reject conflicting
assignments, unknown values, impossible dependencies and missing required
implementations before dispatch. An intentional exception identifies the
rule it overrides and gives a reason. Rule order alone cannot settle a conflict.

Keep executable code, platform branching and resource manipulation in tested
adapters. A new capability profile should compose existing operations. A new
native mechanism may genuinely require a new adapter. Avoid a language that
gradually acquires a second implementation of every platform.

## Workflows, dependencies and independence

A workflow describes the behavior of a subject as its state changes. The
engine distinguishes **execution order**, **conditions for proceeding** and
**cleanup duties**. Running a step later does not automatically make every
earlier assertion its prerequisite.

```yaml
workflow: new_vault
applies_when: {profile: writable}
fixture: empty_destination
steps:
  - {id: create, action: create}
  - {id: open_new, action: open, requires: [create]}
  - {id: write, action: write, requires: [open_new]}
  - {id: read_back, action: read, requires: [write]}
  - {id: close_new, action: close, requires: [open_new]}
  - {id: reopen, action: open, requires: [close_new]}
  - {id: verify_saved, action: verify_bytes, requires: [write, reopen]}
  - {id: close_again, action: close, requires: [reopen]}
cleanup: release_verified_resources
```

The list fixes the sequence. Each `requires` entry specifies a necessary
earlier result. Here `open` includes mounting. An adapter that exposes an
unlocked but unmounted state can split these transitions. Each step has an
identity, even when two steps invoke the same action. Preconditions include
the continued validity of the fixture and ownership of affected resources.

| Starting state | Request | Expected result and resulting state |
| --- | --- | --- |
| Empty destination | Create | Publish a closed vault. |
| Occupied destination | Create without replacement permission | Refuse and preserve the original object. |
| Closed | Open with a wrong credential | Refuse and leave the vault closed. |
| Closed | Open with a valid credential | Mount with the access promised by the profile. |
| Mounted | Open the same source again | Refuse and preserve the first session. |
| Mounted read-only | Write | Refuse and preserve the original bytes. |
| Mounted and busy | Close normally | Refuse and keep the session usable. |
| Mounted and idle | Close normally | Release this session's resources and leave the vault closed. |

- If creation fails, opening the new vault and closing that session are
  **BLOCKED**. Preserve the causal link to creation.
- If writing fails, closing the verified open session can still succeed.
  Checking persistence of the failed write remains blocked.
- If an action partially acquires resources, the executor still checks for
  them and performs authorized cleanup. A blocked workflow step cannot excuse
  a leak. A successful cleanup cannot erase the first failure.
- Dependencies can require a particular state or output. A correctly refused
  create passes its check but produces no vault for a subsequent open.

### Introduce independent tests selectively

Start with the natural user journey. **Keeping a dependency is a valid design
decision.** Report its cost before investing in another fixture or workflow.

If opening old data is independently important, add an `open_existing`
workflow with a verified image from an independent source. Record its origin,
version and digest. It can run after failed creation if the environment remains
safe. It cannot establish that a newly created image is readable.

An import-only profile uses the same open, read, write and close operations
against known data. A separate fresh destination lets the engine verify
creation refusal. The compiler can compose these paths from reusable steps
without maintaining a separate script for each combination.

Report direct failures, the number of distinct checks they prevent and how
often that recurs. Show prerequisite chains and shared causes without counting
the same blocked check twice in a total. People and agents use this evidence
to weigh the value of independent coverage against fixture maintenance and
runtime. Any change applies to a future plan.

### Shared invariants

Attach invariants by action, state and scope. Examples include preserving
committed data after reopen, leaving no mount after failed authentication,
preserving a destination after rejected creation, keeping credentials out of
logs and releasing only the resources owned by the session.

An invariant may need a witness. To prove that closing one vault leaves
another usable, keep a second vault open and read it after the first closes.
The compiler must arrange that precondition or expose missing coverage. An
empty set of other sessions provides no evidence for that guarantee.

## Coverage and compilation

Even a small vocabulary can produce a large search space. Eleven hosts,
eight methods, twelve filesystems, two privilege modes, four credential types,
three ciphers and ten workflows give 253,440 combinations before constraints.
Generating them cheaply does not make running or interpreting them cheap.

Keep the product's support promises, the coverage selected for a run and the
capabilities actually observed on a target separate.

| Coverage policy | Appropriate use |
| --- | --- |
| Exhaustive | Every valid combination for a critical guarantee, such as a supported storage lifecycle |
| Pairwise or higher-order | Interactions among pairs or selected larger sets of dimensions |
| Boundary | Empty, minimum, maximum, just-outside and exceptional inputs |
| Risk-based | Configurations with high consequences or a history of instability |
| Change-based | Checks affected by a change to an implementation, profile or dependency |
| Regression | Retain a specific counterexample after a defect is fixed |

Policies can be combined. Record why each check was selected. Keep omitted
combinations discoverable and state which interactions remain uncovered.
An agent can propose a smaller selection, but the selected policy and any
sampling seed are fixed before execution. A quick run cannot claim the
coverage of a full qualification run.

### Compiler output

1. Validate types, constraints, rule conflicts, fixture availability in the
   catalog and workflow graphs. Reject cycles and unreachable required states.
2. Resolve the promised behavior for each valid configuration. Apply coverage
   policy, expand prerequisites and attach applicable invariants.
3. Bind adapter versions, fixture identities, expected observations, deadlines,
   resource claims and cleanup procedures. Emit an estimate of work and the
   expected matrix before starting.
4. Assign each check a stable logical identity derived from its specification,
   subject, configuration, workflow, step and guarantee. A check can contribute
   to several views. Each view retains the link to the same check.
5. Freeze the plan, software versions, product artifact, inputs and mapping
   rules. Keep a content digest separate from the logical identity so a report
   can distinguish a changed expectation from a product regression.

Generated cases are disposable. Retain enough versioned inputs, the frozen
plan and the evidence to reconstruct a run. Do not hand-edit generated variants.
An agent that finds a new counterexample should reduce it to the smallest
useful fixture, rule, workflow or adapter change and show the resulting plan
difference.

## Execution and resource ownership

The scheduler runs ready work in parallel where resource claims permit it.
Dependencies express what must have happened. Resource claims express what
can safely happen at the same time.

- Declare private, shared and exclusive resources, capacity limits and
  ownership scope. Examples include temporary files, accounts, sessions,
  package installations, mount tables, device pools and browser contexts.
- Keep independent working directories, credentials, logs and receipts for
  each execution. Track actual native identities as resources are acquired.
  A name or path alone cannot establish ownership.
- Reserve capacity across concurrent work. Serialize operations that share
  an exclusive product lock, alter the environment or need a stable global
  observation. Unknown conflicts default to exclusive execution.
- Verify release per owner. After concurrent work finishes, compare the
  environment to its baseline and account for every difference. Never hide
  an unexplained change by filtering it out of a snapshot.
- On a stop, timeout or crash, stop scheduling affected work, preserve
  evidence and attempt only verified cleanup. Retain uncertain ownership
  and block conflicting use. Recovery checks the original identity before
  releasing anything. It cannot rewrite the original verdict.

Retries have distinct attempt identities. Reconnecting to collect evidence
does not rerun a command. After an uncertain launch, verify its state before
authorizing another attempt. An intentional concurrency test explicitly
defines its actors, synchronization point and acceptable outcomes. Accidental
scheduler overlap does not prove the same property.

## Evidence, verdicts and reporting

The compiler establishes the relationship between a specification and its
checks. Every observation carries the corresponding identities. Reporting
follows those links, even when a step never starts. It never has to guess the
intended cell from a log message or a generated filename.

Record the run, plan, target, product and adapter versions, configuration,
starting state, action, expected outcome and side effects, observed values,
comparison result, timing, blocking causes, resource disposition and evidence
references. Keep secrets out of reports and reproduction instructions.

### Status vocabulary

| Status | Meaning |
| --- | --- |
| PASS | The required observation matched, including a correctly verified refusal. |
| FAIL | A valid observation contradicted a requirement. |
| ERROR | The framework, worker, transfer or evidence could not establish a valid verdict. |
| BLOCKED | A known unmet dependency, prerequisite or resource conflict prevented evaluation. |
| NOT APPLICABLE | A recorded rule excludes this check in this context. Expose the rule and reason. |
| NOT RUN | The check has no result. Distinguish pending work from work left unstarted after a stop. |
| RUNNING | Execution has started and no terminal result is available yet. |

Keep exclusions visible separately from behavior that has no meaning for the
subject. Unselected combinations and specification gaps belong to the coverage
view and receive no execution verdict. Keep installation, cleanup, recovery
and collection outcomes separate from product checks. A transfer can succeed
for a failed test. An exit code of zero can coexist with an observer error.

### A matrix that preserves causality

Rows identify configurations and starting conditions. Columns identify
actions or guarantees. Users can group, filter or pivot by workflow, platform,
method, filesystem, privilege, fixture and other relevant dimensions. Show
expectation and result together. Color supplements text and symbols.
Green means the expectation held, red identifies a contradiction, amber
indicates a block and purple flags an evaluation error. Label a successful
refusal explicitly so green never implies that a forbidden operation succeeded.

The example below assumes the team has chosen to maintain an independent
existing-vault fixture. A dash marks a step outside the named workflow.

| Configuration and workflow | Create | Open | Read | Write | Close | Persistence |
| --- | --- | --- | --- | --- | --- | --- |
| Alpha · portable · format A · new | FAIL | BLOCKED | BLOCKED | BLOCKED | BLOCKED | BLOCKED |
| Alpha · portable · format A · existing | — | PASS | PASS | PASS | PASS | — |
| Beta · portable · format A · fresh destination | PASS refusal | — | — | — | — | — |
| Beta · portable · format A · import | — | PASS | PASS | PASS refusal | PASS | — |

Without the independent fixture, the second row disappears from the selected
plan. The first row retains its blocked checks. Opening an existing vault
cannot satisfy the guarantee that a newly created vault reopens correctly.

At the overview level, show the first failing action, counts of failed and
unverified checks, cleanup issues and changes since a comparable run. Expand
a cell to its required checks, execution paths, causes and evidence. A mixed
cell might show **9 passed, 1 failed, 3 blocked**. Report an unqualified pass
only when all required checks in the stated scope passed. Preserve partial
results and disclose missing coverage at every level.

### Progress and quality metrics

Keep the counting unit visible. A planned assignment, an action and an
assertion are different units. Count each underlying identity once per metric,
even if it appears under several headings.

| Question | Measure |
| --- | --- |
| How much work is accounted for? | Items with a final status divided by planned items. Count PASS, FAIL, ERROR, BLOCKED and NOT APPLICABLE. Count NOT RUN only once a stop or final cutoff makes it final. |
| Did evaluated behavior match? | `PASS / (PASS + FAIL)` |
| How much planned behavior was evaluated? | `(PASS + FAIL) / applicable selected checks`. The denominator includes blocked, errored and unrun checks. |
| How much of the product promise did we select? | Applicable selected checks divided by applicable checks in the full declared scope. Report policy exclusions and specification gaps alongside it. |
| How often did evaluation break? | `ERROR / (PASS + FAIL + ERROR)` for the same unit and scope. Track shared infrastructure incidents and their blocked impact separately. |

Show an empty denominator as unavailable. A stopped run may be fully
accounted for while many checks remain unrun. Ten passes and ninety blocked
checks give 100% correctness among evaluated checks and 10% evaluated
coverage. Neither a full progress bar nor a high pass rate proves readiness.

## Buttons in a web application

Separate the design system's valid combinations from the assignment of those
combinations to real controls. A new button can reuse an existing profile.

```yaml
dimensions:
  shape: [square, rounded, pill]
  color: [primary, secondary, danger]
  size: [small, medium, large]
  animation: [none, fade, scale]
  motion_preference: [normal, reduced]
  state: [idle, hover, focused, pressed, disabled]

profiles:
  primary_action: {shape: rounded, color: primary, size: medium, animation: fade}
  destructive_action: {shape: rounded, color: danger, size: medium, animation: none}

subjects:
  save: {profile: primary_action, effect: save_document}
  submit: {profile: primary_action, effect: submit_form}
  delete: {profile: destructive_action, effect: request_confirmation}
```

**Component coverage** exercises each selected profile and interaction state.
Check visible keyboard focus, text fit, disabled behavior, reduced motion and
exactly one activation per permitted interaction. Define expected values
independently of the rendered component.

**Application coverage** checks each actual button's assigned profile,
accessible identity and intended effect. A correctly styled Delete button
that submits the wrong form still fails. Repeat component checks in context
where layout, localization, theming or event handling changes the risk.

The human report can show profiles against states and buttons against
assigned behavior. Both views share the same evidence model as the vault
example. Browser-specific mechanisms stay inside the adapter.

## How to evaluate the design

Start with a small set of high-value promises. Compare generated plans and
replayed reports with an existing suite before replacing its execution path.
Use deliberate faults to test the framework itself.

| Experiment | Required result |
| --- | --- |
| Add a supported combination using existing mechanisms | A declaration expands coverage without a new variant script. |
| Change a shared invariant | The plan difference identifies every affected check and leaves unrelated checks stable. |
| Break creation | One direct failure explains dependent blocks. An optional independent opening test retains its own verdict. |
| Allow a forbidden write | The refusal cell fails even if the command exits successfully. |
| Remove a prerequisite or lose evidence | A known missing prerequisite blocks work. Unusable evidence produces an error. Neither shrinks the declared support matrix. |
| Interrupt an operation while it owns resources | Only proved ownership permits release. Conflicting work waits or becomes blocked. |
| Replay the same frozen plan and evidence | The same evaluator and reporter produce identical official results without an agent. |
| Assign a button the wrong effect | The application check fails even when the component profile passes. |

The initial design leaves the concrete DSL syntax, report interface and
coverage budgets open. The enduring test of the design is whether a reviewer
can explain a new promise, its cost and its evidence without reading every
generated case.
