# Storage and configuration

## Installation configuration files

Centralize all AirStrike configuration files under `conf/` at the root of the monorepo. Use TOML syntax and the `.conf` extension. Do not scatter settings across modules or use a `.toml` extension for AirStrike configuration.

- Files supply the installation settings needed to start AirStrike and connect to PostgreSQL. Store application settings that users change through AirStrike in PostgreSQL. Give each setting one owner.
- The Rust backend reads and validates the configuration. Share one interpretation across the backend, runner and agent harness. Supply only the necessary public settings to the frontend.
- Keep local files that contain credentials outside version control. A tracked example must use placeholders. Never publish passwords in a specification, connection error, prompt, screenshot, test log or report.
- If a required value is missing or invalid, identify the file and setting. Do not display its secret value or silently select another service.
- Versioned catalogs and runtime playbooks are part of the product logic. Product test descriptions, fixtures and report profiles are project records. Keep them with their owners.

## PostgreSQL

Use the existing local PostgreSQL service. Do not provision another instance for AirStrike.

| Connection item | Local installation |
| --- | --- |
| Host | `localhost` |
| Port | `5432` |
| Supplied administrator | `dbo`, a superuser |
| Password | The supplied local credential. Read it from private configuration only. |
| Database name | A required configuration value. The name is open. |

The supplied administrator account describes the local installation. The runtime database role and grants remain open. Runtime agents and generated tests must never receive the AirStrike administrator credential. They use only authorized backend operations or isolated test resources.

## What each store owns

| Store | Authoritative records |
| --- | --- |
| AirStrike PostgreSQL database | AirStrike status, application configuration, product information, work status, review decisions, summarized run and attempt results, reports and references to evidence. |
| External product test repository | Versioned test assets and decisions as defined in [Repositories](repositories.md). The product team also owns the raw files and test logs from each run in this repository. |

Keep raw runner output, traces, screenshots, result files and test logs out of PostgreSQL and out of the AirStrike repository. A report stores the summary and links to the raw evidence. It must not embed a copy of the raw log.

For each artifact, record the product, run, attempt, immutable repository revision, relative path and availability. Pin the revision that contains the artifact separately from the revision used to run the tests. If a save fails, preserve known outcomes and mark the evidence unavailable. Withhold any claim that requires it. Verify the run and attempt IDs before retrying the save. Do not repeat product actions to recover a failed upload.

A damaged search index must be recoverable from Git. A new Git checkout alone cannot prove acceptance or restore run history. Back up both forms of authoritative data.

## Consistency rules

- Identify the author, product, time and relevant input revisions for each decision and result. Keep historical evidence distinct from the current state.
- A review decision identifies the exact test description revision, including referenced rules and fixtures. Acceptance never follows a moving branch name.
- Link a saved project record to a real Git revision. If a write succeeds in one store and the next step fails, check the original operation before retrying. Do not create a duplicate revision.
- Separate the platform database from any databases used by tests. An assignment cannot grant access to the platform database by describing it as a target.

This specification sets storage responsibilities. It does not prescribe a database schema or file layout inside a product test repository.
