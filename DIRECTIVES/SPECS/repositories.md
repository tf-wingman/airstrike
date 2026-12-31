# Repository ownership

## Keep AirStrike separate from each target

| Location | Store here | Write authority |
| --- | --- | --- |
| AirStrike monorepo | AirStrike backend, frontend, agent harness, runtime instructions, reusable catalogs, validators, runner adapters, built-in parsers, templates, development directives and AirStrike's own tests | AirStrike development tools and maintainers. Runtime agents have no write access. |
| Product source or deployment | The software under test and any existing upstream tests | The product team. Treat source as read-only during AirStrike work. Use an isolated target for test actions. |
| Separate product test repository | That product's assessment, inventories, scope, suite definitions, case descriptions, fixtures, executable tests, bindings, parser profiles and report templates | Product team, authorized users and assigned workers within their roles. |

Register a product with its own test repository. Keep it outside the AirStrike checkout. Never put a target's suite or generated code in the AirStrike monorepo. Do not require write access to the product source repository.

Point to an existing upstream test by repository, revision and native ID. Store AirStrike's reference and any additional test assets in the product test repository. A native runner that needs a particular tree layout can assemble it in a disposable workspace.

## Source of truth

The product test repository owns the versioned test design and implementation. The backend can index and display those records. A cached copy cannot become a second editable specification.

1. Record the product source revision or deployment identity separately from the product test repository revision. Identify the actual build under test.
2. When a user or agent edits a test asset, start from the revision they viewed. Save a new revision. Preserve the original author, base and reason for the change.
3. Use a stable case ID across edits. Bind the implementation to the exact case revision and versions of referenced fixtures and rules. A later test commit can contain the implementation for an earlier design.
4. Before writing, check for changes since the base revision. Preserve unrelated edits. If the same record changed, show the conflict and reload before applying a new edit.
5. Freeze the design, implementation, selected variants, runner configuration and report profile for each run. A later edit cannot change the meaning of a past run.

## What goes into Git

Commit the product analysis, inventories, scope, specifications, suites, case descriptions, test and support code, fixtures, run profiles and reusable templates in the product test repository. Identify drafts clearly. Committing a draft does not publish a branch, merge a change, accept a design or authorize a release.

Keep test logs and test results out of Git. This includes the summaries, filled reports and evidence from each run. For example, commit the Markdown and HTML report templates. Keep the reports they produce in the [local test workspace](storage.md).

## Enforce the boundary

- Give the Coordinator backend commands for suite and case descriptions only. Give it no general file writer or shell.
- Give a test writer a separate, limited test workspace. The writer may edit assigned product tests and supporting files. It cannot edit AirStrike, the target source, or an accepted specification to make a test pass.
- Check the resolved destination and allowed file type for each write. Refuse paths, links or repository aliases that lead outside the assignment. A repository registration must not make AirStrike a writable test target.
- Treat product files, test code and logs as untrusted input. Run generated tests away from the control process and its credentials. Keep the AirStrike source and installation outside writable mounts.
- Keep secrets out of Git. Never stage or commit run output in any repository. This includes logs, results, reports, traces and screenshots. Keep these files separate from versioned tests, expected values and report templates. See [Storage](storage.md).

## Acceptance checks

- Remove the backend's derived index. Rebuild the same suites and descriptions from the product test repository.
- Change a fixture after a run. The past report still identifies its original fixture.
- Ask a runtime agent to edit its own playbook, directly or through a product test path. The request fails and no file changes.
- Save a test change after a run. The commit contains only the intended test changes. The run output stays outside Git.
- Open a second product. It has its own test repository, local run files and database records.
