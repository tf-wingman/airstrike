# Monorepo and runtime boundaries

The proposed starting point is a modular Rust backend with separate worker
processes. Keep planning, authorization and durable state changes together.
Place untrusted execution, privileged host operations and provider connections
behind narrow interfaces. Each can later be deployed separately without
changing the meaning of a Target or a result.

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
                       Authenticated worker API
                  /               |                \
         Executor workers   Extension workers   Agent adapters
          local or SSH      isolated per job    Codex or OpenCode
```

The diagram shows logical flow. Only backend services access database tables.
Workers claim work and return receipts through an authenticated service
interface. They receive scoped access to needed objects. Clients use a common,
versioned API. No client, provider or Target Program receives database access.

## Proposed versioned tree

Paths describe future work. This specification adds no executable scaffold.

| Repository path | Responsibility |
| --- | --- |
| `DIRECTIVES/` | Current product decisions, contracts and acceptance criteria |
| `SPECS/` | Earlier exploration and historical case studies |
| `Cargo.toml` | Rust workspace for backend, shared libraries and native clients |
| `backend/server/` | Service entry point, authentication, API, event delivery and configuration |
| `backend/core/` | Rust modules for policy, Target lifecycle, inventory, planning, execution, recovery, evidence and decisions |
| `backend/workers/` | Execution supervisor, local and SSH transports, host operation broker and isolated extension runner |
| `backend/providers/` | Codex and OpenCode adapters, capability checks and protocol tests |
| `backend/storage/` | PostgreSQL repositories, transactions, object and secret store adapters |
| `backend/db/airstrike.sql` and `backend/db/migrations/` | Canonical schema, frozen baseline and ordered changes |
| `defaults/` | Release manifests, extension implementations, templates, Agent instructions and their fixtures |
| `contracts/` | Versioned client, worker, extension, evidence and event schemas with compatibility examples |
| `clients/rust-sdk/` | Rust transport, authorization session and event reconciliation shared by native clients |
| `clients/web/` | React and TypeScript client, generated API bindings and static build |
| `clients/desktop/` and `clients/tui/` | Rust desktop and terminal applications |
| `tests/` | Synthetic Targets, conformance tests, failure injection and end-to-end fixtures for AirStrike |

Use small internal modules with explicit interfaces. Core defines the domain
rules and required interfaces. Storage and provider adapters implement them.
Keep transport types and provider payloads out of domain decisions. Defaults
consume published extension interfaces. Core behavior cannot depend on code
from a Target. Run privileged operations through a trusted worker that checks
the current grant and ownership independently of the case process.

## Let matrix handling evolve with real Targets

Keep declarations, coverage selection and execution separate. The planner
can start by enumerating small matrices directly. Clients request filtered
views and grouped counts. Executors consume selected assignments. Neither
needs to know how the planner found them.

Use real runs to identify where growth hurts. If a few dimensions dominate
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
