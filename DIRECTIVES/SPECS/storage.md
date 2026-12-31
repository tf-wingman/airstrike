# Storage and configuration

## Installation configuration files

Centralize all AirStrike configuration files under `conf/` at the root of the monorepo. Use TOML syntax and the `.conf` extension. Do not scatter settings across modules or use a `.toml` extension for AirStrike configuration.

- Files supply the installation settings needed to start AirStrike and connect to PostgreSQL. Store application settings that users change through AirStrike in PostgreSQL. Give each setting one owner.
- The Rust backend reads and validates the configuration. Share one interpretation across the backend, runner and agent harness. Supply only the necessary public settings to the frontend.
- Keep local files that contain credentials outside version control. A tracked example must use placeholders. Never publish passwords in a specification, connection error, prompt, screenshot, test log or report.
- If a required value is missing or invalid, identify the file and setting. Do not display its secret value or silently select another service.
- Versioned catalogs and runtime playbooks are part of the product logic. Product test descriptions, fixtures and report profiles are project records. Keep them with their owners.

## Workspace addresses

Listen on loopback by default. The optional `lan_ip` setting adds one private IPv4
address on the same port for a trusted LAN. Both addresses use the same workspace
and operator. There is no separate login. Check the requested host and origin
against the listener. Keep the database connection local.

## PostgreSQL

Use the existing local PostgreSQL service. Do not provision another instance for AirStrike.

| Connection item | Local installation |
| --- | --- |
| Host | `localhost` |
| Port | `5432` |
| Development backend account | `dbo`, the supplied local superuser |
| Password | The supplied local credential. Read it from private configuration only. |
| Database name | `airstrike` |

Use this account for the backend in the local development environment. Keep the credential private to the backend. Runtime agents and generated tests use only authorized backend operations or isolated test resources.

## What each store owns

| Store | Authoritative records |
| --- | --- |
| AirStrike PostgreSQL database | AirStrike status, application configuration, product information, work status, review decisions, summarized run and attempt results, reports and references to evidence. |
| External product test repository in Git | Versioned test assets and design decisions as defined in [Repositories](repositories.md). |
| Local workspace of that product test repository | Raw results, test logs, traces, screenshots and the summary and detailed report in both Markdown and HTML. Use a Git-ignored output directory outside the disposable runner workspace. |

**Never commit logs, test results or generated reports to Git.** The rule applies to every repository. For each run, save the summary and detailed report in PostgreSQL and write both formats to the test workspace. Link to the local evidence. Keep raw output out of PostgreSQL.

Identify each raw file by product, run, attempt and path within the output directory. Record the source and test revisions as inputs to the run. Writing a file never changes a case revision or its acceptance. If a file is missing, preserve known outcomes and mark the evidence unavailable. Do not repeat product actions to recover a failed save.

Rebuild the test index from Git. A new checkout does not restore approvals, run history or local files.

## Consistency rules

- Identify the author, product, time and relevant input revisions for each decision and result. Keep historical evidence distinct from the current state.
- A review decision identifies the exact test description revision, including referenced rules and fixtures. Acceptance never follows a moving branch name.
- Link each versioned test asset to a real Git revision. If a write succeeds in one store and the next step fails, check the original operation before retrying. Do not create a duplicate revision.
- Separate the platform database from any databases used by tests. An assignment cannot grant access to the platform database by describing it as a target.

This specification sets storage responsibilities. It does not prescribe a database schema or file layout inside a product test repository.
