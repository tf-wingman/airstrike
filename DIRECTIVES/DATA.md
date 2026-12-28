# PostgreSQL and durable Target state

Use one PostgreSQL database named `airstrike` with a schema per business
domain. Local development uses local `psql` and the supplied `dbo` account
for bootstrap. Supply its password through protected local configuration
outside version control. Never distribute it to clients, Agents, workers,
examples or logs. Provision restricted service roles separately.

This is a logical design for the [proposed workspace](ARCHITECTURE.md).
The table names identify responsibilities. Migrations and DDL belong to
implementation.

## Domains and ownership

| Schema | Representative relations | Ownership and invariant |
| --- | --- | --- |
| `catalog` | `release`, `core_revision`, `default_revision`, `extension_role` | Release-owned. Only the release process can publish. Core roles cannot be extension roles |
| `access` | `principal`, `target`, `principal_in_target`, `grant_revision` | Principals may join several Targets. Each membership has its own rights and effective dates |
| `enrollment` | `host_identity`, `host_alias`, `dedication` | A Target can enroll many hosts and VMs. Dedication applies to each enrolled identity |
| `inventory` | `inventory_revision`, `resource`, `requirement`, `capability_observation`, `resource_in_inventory_revision` | Target declarations and measured capabilities remain distinct |
| `specification` | `source_snapshot`, `matrix_revision`, `subject`, `dimension`, `action`, `behavior`, `rule_revision`, `fixture_revision`, `case_revision` | Target intent, scenarios, mappings and provenance |
| `program` | `definition`, `revision`, `binding`, `invocation` | Target implementations, ancestry, active extension selections and supervision |
| `agent` | `connection`, `instance`, `turn`, `message`, `permission_request` | One Target per conversation and per provider binding |
| `planning` | `campaign`, `campaign_revision`, `plan`, `obligation`, `assignment`, `planned_check`, `planned_check_in_obligation`, `claim` | Target-local selections, immutable accepted contents, placement constraints and explicit mappings |
| `execution` | `run`, `job`, `trial`, `attempt`, `reservation`, `lease`, `receipt` | One job per run and assignment, versioned control state, current ownership and append-only receipts |
| `evidence` | `object_version`, `observation`, `grade`, `assessment`, `check_result`, `report` | Raw identity, typed facts and revisioned derivations |
| `recovery` | `incident`, `attempt_in_incident`, `intervention`, `verification`, `proposal` | Incidents, affected work, authority and remedies |
| `audit` | `decision`, `command`, `event`, `outbox_entry` | Actor, request identity, history and reliable delivery |

## Enforce the boundary twice

1. Resolve a verified actor and its membership before establishing a Target
   context. Pass the Target explicitly through every command, background job
   and service query. Do not trust the ID supplied by a client as proof.
2. Every Target-owned row carries non-null `target_id` referencing
   `access.target`. Give each referenced Target-owned parent a unique
   `(target_id, id)` key. Child links reference that pair, including on
   relationship tables. For example, `execution.attempt(target_id, trial_id)`
   must match `execution.trial(target_id, id)`. Also constrain related records
   to the same plan and run where required. A valid foreign key to an
   unrelated run in the same Target would still corrupt the report.
3. Use PostgreSQL row security for reads and writes with transaction-local,
   server-established context and explicit membership checks. Missing context
   denies access. Apply both visibility and write checks. Revoke broad table,
   schema and function privileges. Service roles do not own tables and lack
   superuser and `BYPASSRLS` rights. Force row security where appropriate.
   Keep privileged enrollment, migration and release paths distinct. The
   application must remain safe under connection pooling and failed requests.
4. Keep release rows separate from Target rows. An extension binding selects
   exactly one shipped default revision or same-Target Program revision.
   Enforce its compatible role and a single active selection per Target and
   slot. A clone pins its origin and digest. Core has no override slot.
5. Scope uniqueness, cache keys, event subscriptions, work queues, object
   access and exports consistently. Translate privileged conflicts to safe
   errors. An enrollment conflict cannot disclose another Target's identity.

PostgreSQL describes row security defaults and privileged bypass behavior at
https://www.postgresql.org/docs/current/ddl-rowsecurity.html

## Identity, history and constraints

- Use singular `snake_case` names and native `uuid` primary keys with UUIDv7
  defaults for domain rows. Preserve IDs across import. Verify support in
  the chosen PostgreSQL version. Keep provider identifiers separately unique
  within their issuing server and account. Identity is never authorization.
- Use `smallint` IDs and stable unique codes for small product-owned lookups.
  Seed each ID explicitly. Reserve retired IDs. Keep taxonomy distinct from
  workflow state. Model relationships as `x_in_y` with endpoint foreign
  keys and a uniqueness rule reflecting allowed repeats, role and order.
- Record `created_at`, plus `updated_at` on mutable rows and `deleted_at` for
  soft deletion. Use `timestamptz`. Capture event times such as `observed_at`
  separately. Use explicit units for capacity and duration. Keep typed facts
  queryable. Validate flexible `jsonb` payloads and separate provider-native,
  public and internal representations.
- Make accepted versions immutable. Point mutable heads to versions with
  conditional updates. Distinguish event time from authoritative sequence.
  Record corrections, supersession and actor without rewriting history.
  Restrict deletion of referenced evidence, cascade only disposable dependents
  and null optional links only where history remains meaningful.
- Index active Target-local names, plan plus logical key, run plus outcome,
  ready work by priority and time, active reservations by resource, events
  by stream and sequence and open incidents by Target. Validate with real
  query plans before adding more indexes.

The native UUID functions are described at
https://www.postgresql.org/docs/current/functions-uuid.html

## Transactions that must hold under contention

| Operation | Atomic guarantee |
| --- | --- |
| Update working definitions | Check base revisions and permissions, write versions, update heads and record the author and reason together |
| Apply a user decision | Record who requested and applied it, the affected revisions and any replacements or retirements. Never transfer an approval to a materially changed rule |
| Enroll or retire a host or VM | Lock the enrolled resource identity. An active uniqueness constraint prevents concurrent dedications. Retain the claim during draining and quarantine |
| Accept a plan | Persist immutable inputs, mappings, digest and initiating actor together. The Coordinator can initiate a run without user review |
| Start work | Unique key by Target, actor, operation and request ID. Reject a repeated key with a different content digest. Commit run and work request together |
| Reserve capacity | Lock the requested resources and any declared capacity dependencies in a stable order. Check available capacity and incompatible claims before issuing the ownership generation |
| Ingest evidence | Deduplicate by producer and event identity. Persist receipt, ownership validation, derived state and outgoing event consistently |
| Activate a clone | Verify role, source, permissions and base binding. Switch the active revision and append the decision together |

Do not hold a database transaction open during SSH, file transfer or an
Agent turn. Store pending work in an outbox in the same transaction as the
state change. Deliver with retry and deduplicate at the consumer. A committed
dispatch request alone cannot prove an external effect occurred.

## Files, retention and restoration

Store file bytes in private object storage with Target-scoped keys. PostgreSQL
holds identity, version, location, digest, size, content type, producer,
classification, lifecycle and related evidence IDs. Stage an upload, verify
the bytes and finalize the reference. Detect missing objects and reap abandoned
uploads after reconciliation. Track original availability independently from
derived report readiness.

Define retention by Target and data class. Minimize and redact before storage
and model access. Archive disables new work and drains existing work. Purge
requires explicit authority, dependency checks and recorded disposition across
objects, indexes, credentials, provider state and the backup lifecycle.
Preserve a visible loss-of-replay marker if an input expires. Restore consistent
database and object versions together. Expire old leases, invalidate grants
requiring renewal and reconcile external ownership before enabling dispatch.

## Schema release test

Maintain the complete current schema and lookup seeds in
`backend/db/airstrike.sql`. Freeze the initial migration with its own SQL
snapshot. Every released change has an ordered immutable migration and a
matching update to the canonical schema and application mappings. Compare a
clean installation with a baseline upgraded through every revision, including
constraints, indexes, grants, policies and lookup IDs. Exercise cross-Target
foreign keys, missing context, pooled rollback, competing reservations and
duplicate receipts under the actual restricted service roles.
