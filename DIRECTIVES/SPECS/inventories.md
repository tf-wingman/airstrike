# Inventories and product assessment

## Three finite catalogs in AirStrike

A catalog defines the choices available to an agent. Use stable IDs and versions. Each ID has one meaning. Keep the definitions with the module that implements them. An agent selects an entry or records a gap. Only a reviewed AirStrike development change can add a capability.

| Catalog | What an entry defines | Example |
| --- | --- | --- |
| Product analysis questions | When the question applies, evidence to inspect, answer fields and stop condition | If a request can repeat, identify the request key and the effects that must occur once. |
| Testing methods | How to choose inputs or events and how to check the result. Include required fields, applicability and validation rules. | Choose inputs below, at and above a size limit. Specify the unit and the inclusive side. |
| Test implementation methods | How to implement and observe the test. Include supported boundaries, required tools, fixtures, collection, execution, evidence and cleanup. | Call a public function with a native test runner, or send requests to a local service and read saved state. |

Record supported combinations of the testing and implementation methods. A browser cannot establish a database commit from a success message alone. A local function call cannot establish that a package installs.

Keep the method name separate from the purpose, test boundary, input choice, expected-result rule, environment, run trigger and need for a person. For example, a regression test can use generated inputs, compare a reference model and run in a component test.

## Choose an implementation

A testing method can have several implementations. Record the native framework, required capability and evidence for each supported implementation. Prefer the product's existing harness when it can verify the claim. The examples below illustrate the catalog. Add adapters as products need them.

| Implementation | Capability to verify | Evidence to collect |
| --- | --- | --- |
| Direct call in a native test | Load the selected build and invoke the public entry point. | Returned value, exception or state and native assertion. |
| Local service or command | Start the real component with isolated data and supported options. | Request and reply or process output, status and subsequent state. |
| Browser journey | Drive the actual page and control the required accounts. | User action, submitted values, visible outcome and saved result when required. |
| Controlled worker or cluster | Control the schedule, service state and point of interruption. | Event order, effect count and independent reads before and after recovery. |
| Installed artifact | Provision the required host and identify the installed package. | Installed version, platform, compatibility result and cleanup. |

The backend filters entries by the required observation and supported method. Report a missing implementation separately from an unavailable host. A host limit can block execution without changing the method needed.

## Product records in the product test repository

| Inventory | Minimum content |
| --- | --- |
| Software surfaces | Interfaces, public functions and methods, commands, routes, screens, background jobs and events. Link each public operation to the relevant implementation symbols, aliases and callers when available. |
| Product behavior | Actors, resources, supported configurations, preconditions, state changes, visible results, prohibited effects and source evidence. |
| Assessment answers | Question ID, subject, answer, evidence status, reference and unresolved choice. |
| Existing tests | Repository, access, revision, native test ID, implementation method, fixtures, checks, tested variants and limits. |
| Planned coverage | Scope decision, obligation, selected methods, suite, case revision, variants and bindings to executable checks. |

Use the product's own registries before asking an agent to enumerate items. Compare exported names, routes, command catalogs, runtime registrations and runner collection where possible. Retain unmatched names, aliases, dynamic entries and unexamined locations. An internal helper can explain an operation without needing its own suite.

Compare the product's declared inputs with the inputs its interface forwards or supplies itself. Identify conflicting names and rejected values. Keep a source-only finding separate from a verified runtime registration.

Look for companion test repositories in build scripts, documentation, CI dispatches and fixture references. Record who owns the suite, where it lives, which fixtures it needs, who runs it and what result is visible. Record inaccessible, external and unknown sources. A reference to a private job cannot establish its checks or results.

## Assessment questions

Apply the first five questions once to each product or materially different product area. Apply the remaining questions only where the trigger exists. Link shared answers instead of asking the same question for every function.

| ID | Trigger | Question and required answer |
| --- | --- | --- |
| P1 | Functionality | What does the product promise? Name the operation, contract and result. |
| P2 | Product stage | Which versions and features are stable, experimental or being retired? Record the support policy or the gap. |
| P3 | Users | Who depends on the operation? Identify the actor, task and impact of failure. |
| P4 | Environment | Which builds, hosts and services matter? Separate supported combinations from available targets. |
| P5 | Risk | What can go wrong? Distinguish observed defects from plausible failures. |
| Q1 | Action | What changes, what stays unchanged and when can both be observed? |
| Q2 | Conversion | Can missing, empty, normalized and malformed inputs have different effects? Identify each relevant class. |
| Q3 | Limit | Which unit, precision and boundary apply? Identify values on the relevant sides. |
| Q4 | Ownership | Who can read or change the resource? What state must survive a refusal? |
| Q5 | Durable change | When must the change become visible to a fresh reader? |
| Q6 | Retry or queue | What identifies a duplicate? What happens if the reply is lost after the write? |
| Q7 | Concurrency | Which order of operations can produce a wrong result? Identify the actors, pause point and allowed results. |
| Q8 | Resource lifetime | Who owns each acquired resource? What must survive a failed close and disappear after a retry? |
| Q9 | Configuration | Which options interact? Which combinations are valid, rejected or impossible to invoke? |
| Q10 | Dependency | Which interface must be real? What can be replaced without hiding the failure? |
| Q11 | Existing evidence | Which existing assertion checks the same fact at the required time? |
| Q12 | Delivery | Which installation, upgrade, rollback or removal path must preserve behavior or data? |

Use the recorded product facts to activate questions. Keep unresolved triggers visible. An agent can add evidence that activates a question. It cannot silently remove an applicable question. Ask the user only when available evidence cannot resolve a decision that affects the plan.

For each answer record **supported**, **unknown**, **conflicting** or **inapplicable**. Give a source location and revision, observation, user decision or reason for missing evidence. A current code path can establish present behavior. It cannot by itself resolve a disputed product requirement.

## Evidence for method selection

| Method | Required evidence before claiming coverage |
| --- | --- |
| Fixed example or boundary | Concrete inputs and an independent expected value or refusal. Give units and limits where relevant. |
| Decision table | Each selected condition row and its expected effect. Identify missing or contradictory rows. |
| Property-based testing | Input domain, generator, rule, trial budget and replay information. Record actual trial counts or mark them unknown. A fixed fallback cannot prove generation. |
| Pairwise testing | Factors, levels and constraints. Independently count feasible value pairs across distinct factors. Compare planned and executed pairs against that same total. Label a representative sample as a sample. |
| Workflow or recovery | Starting state, action order, interruption if any, intermediate checks, final state and cleanup. |
| Reference comparison | Independent reference or simpler model, input, fields compared, normalization and justified tolerance. |
| Metamorphic testing | Original input, allowed transformation, conditions for equivalence and required relation between the two outputs. |
| Fuzzing | Target entry point, starting inputs, limits, failure signal and saved input for replay. Record the build and instrumentation. |

Track methods observed upstream, supported by AirStrike, selected for this plan and actually executed separately. A file on disk, a collected test ID and an observed assertion establish different facts.

These examples specify what the labels mean. Advertise a method as supported only when its specification rules, implementation path and checks exist. A method observed in an upstream test can remain unsupported in AirStrike.

## Stop and account for omissions

Compare the independently discovered list with the completed records. Show missing IDs for each difference.

- Discovered operations without a scope decision.
- Applicable questions without an answer status.
- Required obligations without a specification.
- Specified checks without a collected executable binding or an assigned manual procedure.
- Required checks without matching evidence for the selected build and variant.

Stop assessment when the relevant questions and operations have dispositions or a work limit applies. Preserve the remaining work. An unknown answer is different from an unexamined question.
