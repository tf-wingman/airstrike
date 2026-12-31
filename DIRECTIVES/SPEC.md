# AirStrike product specification

## Testing scope

AirStrike is an agentic software testing framework for any software product or project. Every project requires a runnable or deployed target. Source-only testing is out of scope.

- **Black-box testing** exercises a URL, deployed instance, binary or application through its exposed interfaces.
- **White-box testing** uses the source code alongside the runnable or deployed target to design and conduct tests.

A project can use both modes.

## Technology stack

- **Backend** — Rust.
- **Frontend** — ReactJS and TypeScript. The build must produce a static single-page application suitable for future hosting on Amazon S3 behind a CDN.
- **Database** — Use the existing PostgreSQL instance. Do not provision a separate instance for AirStrike.

The backend must read all database connection settings from a configuration file. Do not hardcode them. The initial local configuration uses `localhost` on port `5432` with user `dbo` and the supplied password. Keep the password in the local configuration file outside version control.

## Storage

| Location | Contents |
|---|---|
| Product-specific Git repository | Executable test cases and supporting test code, maintained by AirStrike agents |
| AirStrike PostgreSQL database | Product assessments, testing strategies, Spec Matrices, test case metadata, execution history, results and reports |
| AirStrike codebase | Framework implementation, supported testing methods, runtime playbooks and development directives |

## Agent instructions

`DIRECTIVES/` holds the product specifications and architectural decisions that guide coding agents building and maintaining AirStrike.

For the first version, AirStrike runs each runtime agent in its own Codex instance on the machine running the AirStrike backend. AirStrike explicitly selects `gpt-6.1-sol` with reasoning effort `high` for every instance.

Each agent-driven stage has its own Markdown playbook. Its prompts, context and instructions tell runtime agents what to examine, which questions to ask, what decisions to make, what output to produce and when to stop.

Each playbook has a lowercase name and lives in the module that uses it, under version control alongside that module’s code. There is no central playbook directory.

## Testing workflow

For the first version, AirStrike assumes that test hosts, resources and dependencies are available and prepared before the workflow begins.

| Stage | Responsibility and output |
|---|---|
| 1. Product assessment | Assess the product across the five dimensions below and record the findings. |
| 2. Testing strategy | Define scope, priorities, exclusions, testing budget and stopping conditions. |
| 3. Method selection | Select applicable methods from the supported inventory within the strategy’s boundaries. |
| 4. Test specification | Describe what each test case family must verify using the selected method’s specification format. |
| 5. Test implementation | Translate the specifications into an inventory of reusable, executable test cases. |
| 6. Test execution | Run selected cases, collect evidence and report results. |
| 7. Test maintenance | Investigate failures, identify coverage gaps, maintain existing cases and propose revisions. |

AirStrike orchestrates agents to plan, specify, implement and maintain tests and consolidate results into reports. Deterministic programs execute test cases and enforce the strategy’s scope, budget and stopping conditions.

During maintenance, agents distinguish product defects, test implementation defects, environment limitations, incorrect specifications and insufficient evidence. Agents may propose specification corrections. They must never silently change a specification to make a failing test pass.

## Product assessment

Agents examine the target and any available source code across five independent dimensions to inform the testing strategy and method selection.

| Dimension | Guiding question |
|---|---|
| Functionality | What does the product do, and what behavior does it guarantee? |
| Product stage | How mature is the product? |
| Intended users | Who uses the product, for what purpose and how much do they rely on it? |
| Operating environment | Where and under what conditions does the product operate? |
| Risk | What can realistically go wrong, and what consequences does the evidence support? |

Agents ground each assessment in available evidence and mark unsupported conclusions as unknown.

## Testing method inventory

AirStrike maintains a defined inventory of supported software testing methods. Each method defines its own format for specifying test case families. Agents use the product assessment and testing strategy to select methods. Users can activate additional methods from the inventory.

Neither agents nor users can add methods through AirStrike. Developers introduce new methods through project pull requests so support can expand incrementally.

### Feature Testing

Feature Testing is currently AirStrike’s only supported method. Its only specification format is the multidimensional Spec Matrix. A product can have multiple named Spec Matrices, one per feature testing group (test case family). All configurations for a group belong to its matrix.

Each Spec Matrix can define custom dimensions alongside Host, Resource and Operation. Each matrix specifies the permitted values for each dimension.

| Initial field | Role | Meaning |
|---|---|---|
| Host | Dimension | Where the test runs |
| Resource | Dimension | What the test operates on |
| Operation | Dimension | The action performed |
| Enabled | Cell attribute | Whether to execute or skip the operation |
| Expected outcome | Cell attribute | The observable result required for the operation to pass |

AirStrike deterministically generates the Cartesian product of the permitted value sets. Each combination identifies one potential cell. Compatibility constraints and coverage selection are separate from generation. A run need not include every generated cell.

Each configuration can have its own applicable operations. Each cell independently specifies whether to run the operation and what outcome to expect. To verify that the product rejects an operation, enable the cell and specify the expected rejection.

Each matrix supports additional cell attributes. The UI can display different two-dimensional views of the same matrix.
