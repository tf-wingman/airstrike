# AirStrike directives

AirStrike helps people and Agents review what a project promises and what
its tests actually establish. Each project is an independent **Target**.
People manage testing through **Resources** and **Spec Matrices**.
Programs turn those declarations into reusable cases, controlled runs and
evidence a reviewer can inspect.

Start with the [product decisions](PRODUCT.md) or walk through
[one case, four assignments and eight assertions](ACCEPTANCE.md).
These are design specifications. The earlier [product exploration](../SPECS/PRODUCT.md)
and [Lurker study](../SPECS/LURKER.md) remain available for context.

## Decisions that shape the design

- The Coordinator Agent can start testing and iterate without waiting for
  review. Users decide when to ask for reports, summaries or an architecture
  review and which details to correct, remove or approve in chat.
- Use deterministic testing whenever it gives equal or better evidence.
  Reserve Agent testing for high-impact questions where it adds something
  material. This applies even to AI-native Targets. Token consumption does
  not govern the choice.
- A Target can have many resources, including hosts and VMs. Each enrolled
  host or VM belongs to one Target. Keep live Target work outside Git.
  AirStrike core and shipped defaults change through releases.
  People and Agents customize extensions through Target-owned clones.
- Executors own scheduling, environment preparation and cleanup. A Test Case
  owns one scenario. Results preserve individual promises, missing evidence
  and failures even after recovery.
- A Solver of Last Resort can act within preapproved recovery limits. Going
  further requires approval. A separate Agent reviews incidents for changes
  to future cases and deterministic procedures.

## Find a decision

| Question | Directive |
| --- | --- |
| What does a reviewer maintain and what do we count? | [Product and terminology](PRODUCT.md) |
| How does discovery become a reliable inventory? | [Targets and resources](TARGETS.md) |
| How do I define columns, generate configurations and tick requirements? | [Spec Matrices](SPEC_MATRIX.md) |
| How would two matrices for the same product differ? | [Lurker vault and key examples](LURKER.md) |
| Which deterministic Programs and AI Agents exist, and what does each do? | [Program catalog](PROGRAM_CATALOG.md) |
| Who supervises each Program and who can edit it? | [Program Tree](PROGRAMS.md) |
| How does an Agent connect, select a model and resume work? | [Agent runtime](AGENT_RUNTIME.md) |
| Where does Agent testing add value and how is uncertainty handled? | [Evaluation strategy](EVALUATIONS.md) |
| What happens during a run, interruption or retry? | [Test Executors](EXECUTION.md) |
| What does a result prove and how can it be replayed? | [Evidence and reporting](RESULTS.md) |
| When may a Solver intervene and how do we avoid repeating the incident? | [Recovery and learning](RECOVERY.md) |
| How do I launch a Campaign, control jobs, read matrix lights and inspect case logs? | [Web, desktop and TUI](CLIENTS.md) |
| What belongs in the repository and where do live edits go? | [Architecture](ARCHITECTURE.md) |
| How does PostgreSQL protect independent Targets and history? | [Data and storage](DATA.md) |
| How can we challenge this design before scaling it? | [Acceptance experiments](ACCEPTANCE.md) |

## Design questions worth reviewing

| Question | Proposed starting point | Why it matters |
| --- | --- | --- |
| How do we spot a mistaken expectation? | Keep the assumption, its source and each run's results together. Compare revisions whenever the user asks | A changed expectation can explain a new pass even if the product never changed |
| What must be reproducible? | Recompute decisions from frozen observations without another model call. Label a new interaction as a fresh experiment | A model or external dependency can change even if the inputs look identical |
| How should large matrices evolve? | Keep coverage selection separate from execution. Adapt the planner and views as real Targets grow | The same declaration can support several coverage strategies without rewriting cases |

The strongest early check is whether a reviewer can understand one changed
promise, the work it affects and the evidence for it without opening every
generated case. If that fails, adding more automation will amplify the
original review problem.
