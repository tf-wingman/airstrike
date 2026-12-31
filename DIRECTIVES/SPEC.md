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

## Agent instructions

`DIRECTIVES/` holds the product specifications and architectural decisions that guide coding agents building and maintaining AirStrike.

AirStrike orchestrates runtime agents to analyze products, author and maintain test cases, run tests and consolidate results into reports.

Runtime playbooks contain the prompts, guiding questions, context and instructions that steer these agents. Each playbook has a lowercase name and lives in the module that uses it, under version control alongside that module’s code. There is no central playbook directory.

## Product assessment

AirStrike agents assess each product along five independent dimensions to decide what to test, which methods to use and how much testing is justified.

| Dimension | Guiding question |
|---|---|
| Functionality | What does the product do, and what behavior does it guarantee? |
| Product stage | How mature is the product? |
| Intended users | Who uses the product, for what purpose and how much do they rely on it? |
| Operating environment | Where and under what conditions does the product operate? |
| Risk | What can realistically go wrong, and what consequences does the evidence support? |

Agents ground each assessment in available evidence and mark unsupported conclusions as unknown.

## Testing method inventory

AirStrike maintains a defined inventory of supported software testing methods. Agents analyze the target and any available source code to determine which methods apply and select which to use. Users can activate additional methods from the inventory.

Neither agents nor users can add methods through AirStrike. Developers introduce new methods through project pull requests so support can expand incrementally.

### Feature Testing

Feature Testing is AirStrike’s first supported method. A product can have multiple named Spec Matrices, one per feature testing group. All configurations for a group belong to its matrix.

Each Spec Matrix is multidimensional and can define custom dimensions alongside Host, Resource and Operation. Each matrix specifies the permitted values for each dimension.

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
