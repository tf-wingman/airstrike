# AirStrike product specification

AirStrike helps a team decide what to test, write the tests and verify the results. It must work on a new product without a built-in list of that product's features.

These files are the source of truth for coding tools that build and maintain AirStrike. Keep product decisions here. A new team must be able to rebuild the same behavior from this directory.

## How it works

1. Discover the product's operations and inspect available tests independently.
2. Decide what to verify. Choose the smallest test that can expose each failure.
3. Write one test description for the user and the test writer.
4. Implement the tests. Run them on user request or on a user-defined cron schedule. Report the evidence and any gaps.
5. Revisit affected decisions when the product, requirements or tests change.

## Read in this order

| Specification | Decision it controls |
| --- | --- |
| [Workflow](workflow.md) | How work moves from product discovery to release evidence. |
| [Inventories](inventories.md) | Which questions, testing methods and implementation methods an agent can select. |
| [Derive a suite](design-rules.md) | How an agent selects useful tests from product behavior alone. |
| [Test descriptions](cases.md) | The shared case language, review sheet, variants and executable bindings. |
| [Campaign executor](executor.md) | How AirStrike supervises native runners, manages resources and recovers interrupted work. |
| [Execution and reports](execution.md) | How a product profile drives collection, execution, parsing, reporting and logs. |
| [Repositories](repositories.md) | What belongs to AirStrike and what belongs to each product test repository. |
| [Storage and configuration](storage.md) | How Git, local PostgreSQL and centralized TOML configuration work together. |
| [Runtime agents](runtime.md) | How the Rust harness builds context and controls local Codex agents. |
| [User workspace](workspace.md) | My Profile, stage controls, cron schedules, review views and Coordinator permissions. |
| [Themes](themes.md) | Six reference palettes, color roles and contrast requirements. |
| [Evaluate AirStrike](evaluation.md) | How to measure independent discovery and compare it with 17 public suites. |
| [Open decisions](decisions.md) | Choices that require product or installation input before implementation. |

## Product boundary

- Accept a running application, deployed service, package or source checkout within the user's authorized scope. A project can combine these inputs.
- In black-box work, use public interfaces and observations. In white-box work, also use the authorized source. A source review can produce a plan. A test result requires execution against an identified target.
- Establish what the product promises, which behavior matters, what the team can observe and where testing stops. State what evidence is missing.
- Test how the product uses a dependency. Test a dependency itself only when the user includes it in scope.
- Keep a trace from the product evidence to the scope decision, test description, executable test, observation and report.

## System boundary

Use one monorepo. Build the backend in Rust. Build the frontend in ReactJS and TypeScript. Keep the runtime agent harness, instructions, context selection, prompts, validators and deterministic tools in the same source tree as the features that use them.

| Part | Responsibility |
| --- | --- |
| Frontend | Show product understanding, scope, suites, test descriptions and evidence. Give users direct controls and a collapsible Coordinator chat on the right. |
| Rust backend | Own records, permissions, work assignments, version checks, budgets and the local Codex app-server connection. |
| Runtime agents | Analyze evidence, propose decisions, specify tests, implement them in the designated test workspace and interpret gaps. Each role has a limited assignment. |
| Campaign executor | Manage the run and supervise pytest, `cargo test`, Playwright Test or another supported native runner. |
| Deterministic programs | Discover what can be enumerated, validate records, select work, parse evidence and produce reports. The same recorded inputs and rules must give the same selection and interpretation. |

### Two different kinds of instruction

**Development directives** live in `DIRECTIVES/`. They tell developers and coding tools how to build AirStrike. Never load them as runtime prompts.

**Runtime instructions** are product logic. Keep the system instructions, prompt construction and context rules under source control with their owning modules. Test and review them with the code.

**No AirStrike runtime agent may change AirStrike itself.** This includes its source, directives, runtime instructions, tools, catalogs, permission rules and installed components. Enforce the boundary in the backend and in the execution environment. A prompt alone cannot enforce it.

## Core decisions

1. Use one versioned JSON description per case family for human review and agent implementation. Variants share the procedure.
2. By default, agents analyze, design and implement draft tests automatically. Users control each agent stage in My Profile. Require acceptance of the exact design revision before its evidence can support a release decision.
3. The Coordinator can edit only test suites and test descriptions. It can explain other information that the user is allowed to see.
4. Preserve results and earlier revisions. A correction creates a new record linked to the earlier one.
5. Commit product analysis, test specifications, cases, code and reusable templates in the product's test repository. Keep test logs and results, including filled reports, out of Git. Save summaries and reports in PostgreSQL and in the product's test workspace.

Examples illustrate decisions. They do not supply defaults for a new target. Keep unresolved decisions out of runtime policy.
