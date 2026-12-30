# Monorepo and runtime boundaries

One [Rust service](../backend/server/README.md) owns planning, authorization,
scheduling and durable state changes for an installation. It dispatches
individual steps through a local worker or a pinned SSH connection. Local
dispatch runs in the service process. External commands, browser tasks and
local model clients run in separate processes. Host profiles and provider
grants stay under operator control.

```text
React + TypeScript SPA       Rust desktop       Rust TUI
               \                   |                /
                  Authenticated commands and events
                                  |
                        Rust backend server
              ┌───────────────────┼───────────────────┐
      Target and policy    Planning and runs    Evidence and reports
              └───────────────────┼───────────────────┘
        PostgreSQL + objects ─────┤
                                  |
                  ┌───────────────┼──────────────┐
            Step dispatch   Program settings   Agent adapters
            local or SSH    built-in handlers  Codex or OpenCode
```

All clients use the same versioned API. The server reserves capacity before
dispatch. The worker checks its profile, journals delivery and returns a
receipt for the step. The server applies the accepted plan's collector,
parser and evaluation rules. Only the backend accesses database tables.
No client, provider or Target Program receives database credentials.

## Versioned tree

| Repository path | Responsibility |
| --- | --- |
| `DIRECTIVES/` | Current product decisions, contracts and acceptance criteria |
| `SPECS/` | Earlier exploration and historical case studies |
| `Cargo.toml` | Rust workspace for backend, shared libraries and native clients |
| `backend/server/` | Authentication, API, event delivery, scheduling, Agent orchestration, incidents, configuration and evidence files |
| `backend/core/` | Definition validation, planning, execution transitions, Program handlers, evaluation and reporting |
| `backend/workers/` | Local and SSH dispatch, Host profiles, task isolation, evidence collection and delivery journals |
| `backend/providers/` | Codex and OpenCode adapters, capability checks and protocol tests |
| `backend/storage/` | PostgreSQL repositories, transactions, leases, revision history and evidence metadata |
| `backend/db/airstrike.sql` and `backend/db/migrations/` | Canonical schema, frozen baseline and ordered changes |
| `defaults/` | Embedded Program catalog, starter settings, Agent instructions and report styles |
| `contracts/` | Shared Rust wire types, strict JSON handling and the TypeScript generator |
| `clients/rust-sdk/` | CLI and shared native client transport, credentials, matrix views and themes |
| `clients/web/` | React and TypeScript client, generated API bindings and static build |
| `clients/desktop/` and `clients/tui/` | Rust desktop and terminal applications |
| `examples/` | Public synthetic Targets and reproducible walkthroughs |
| `scripts/` | Local setup, checks and benchmarks. Tests live alongside the owning component |

Use small internal modules with explicit interfaces. Core defines the domain
rules and required interfaces. Storage and provider adapters implement them.
Keep transport types and provider payloads out of domain decisions. Defaults
consume published extension interfaces. Core behavior cannot depend on code
from a Target. Run privileged operations through a trusted worker that checks
the current grant and ownership independently of the case process.

## Let matrix handling evolve with real Targets

Keep declarations, coverage selection and execution separate. The planner
enumerates small matrices directly. For a large filtered grid, select a
[numbered slice](../docs/scale.md#review-one-configuration-slice). The
planner jumps to its first row and records the bounds in the plan. Reporting
keeps the slice's verdicts separate from claims about the entire grid.

Use real runs to identify where growth hurts. If a few matrix parameters dominate
planning time, expand those combinations in batches. If the problem is
review volume, group changes by the rule that produced them. Keep the same
logical identities and coverage accounting as the implementation evolves.
No single strategy or fixed matrix size is required for every Target.

## What belongs where

| Ownership | Source of truth | Permitted writer |
| --- | --- | --- |
| AirStrike core | Reviewed Git revision and built release | Development and release process |
| Shipped defaults | Versioned source, manifest, digest and released bundle | Development and release process |
| Target decisions and activity | Target-scoped PostgreSQL records | Authorized service commands |
| Target file bytes | Private versioned object storage with database metadata | Scoped ingestion and evidence services |
| Credentials | Secret store or protected local configuration | Authorized operator or credential broker |
| Workspaces and caches | Disposable directories outside source trees | Isolated process for the designated Target and attempt |

On release, verify manifests and register immutable core and default
revisions. Preserve artifacts needed by retained plans. Upgrades add available
versions. If an old executable is unsafe or unavailable, prohibit new launches
and explain any lost replay capability. A clone starts from release content
and becomes a Target-owned revision. Its activation changes a binding in
PostgreSQL. There is no writable overlay on the shipped files.

## A live Target never becomes part of the monorepo

- Store source references, accepted snapshots, generated cases, custom
  Programs, fixtures, hosts, chats, approvals, reports, logs and incident
  notes outside the AirStrike checkout. No per-Target directory in Git.
  Ignore rules are a secondary safeguard. A runtime process should have
  no write path to the checkout or release artifacts.
- Read an approved Target source through a snapshot or isolated materialization.
  Keep the original Target checkout unchanged. AirStrike-owned edits and
  generated tests are never automatically committed to either repository.
  Builds that write into a source directory receive a disposable copy.
- Allocate private paths using service-generated Target, run and attempt
  identities. Validate path containment including symlinks, mounts and
  extracted archives. Isolate caches, provider homes and environment variables.
  Never reuse a workspace across Targets.
- A runtime edit saves a revision with author and content digest. Restoring
  from a clean AirStrike checkout plus the protected database, objects and
  configuration must recover Target work. A Git clone alone contains none
  of it. A developer can reproduce a shared defect using an independently
  constructed, sanitized fixture.
- AirStrike can test itself as a Target. Its tested revision is a snapshot
  under the same rules. That status gives its Agents no authority to modify
  the running installation.

## Isolation assumptions

The server, enrollment registry and operators of the backing stores are
trusted infrastructure. Each Target executes on its own enrolled resources. Shared
infrastructure must still isolate authorization, queues, downloads, caches,
search, notifications and backups. Apply per-Target concurrency and fair
scheduling to shared services so one large run cannot monopolize dispatch.
A compromised administrator or a shared service outage exceeds what logical
separation alone can contain. Separate installations are appropriate where
even that trust or failure domain cannot be shared.

Verify the boundary by onboarding a synthetic Target, generating tests,
cloning a parser, running a case and restoring the data in another clean
installation. Both original worktrees must remain unchanged. The restored
Target retains its revisions and evidence, with execution disabled until
hosts, connections and credentials are revalidated.
