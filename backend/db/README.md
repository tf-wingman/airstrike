# PostgreSQL for AirStrike

## Existing PostgreSQL installation

Use a dedicated UTF-8 database on PostgreSQL 18 or later. Have the cluster
administrator provision an owner and a separate login named
`airstrike_service` **before running migrations**. Each migration grants
only the permissions its runtime queries require. For a new database, an
administrator can use the following commands in `psql`. Skip role creation
and password changes for any existing, appropriately restricted accounts.

```sql
CREATE ROLE airstrike_owner LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
CREATE ROLE airstrike_service LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
\password airstrike_owner
\password airstrike_service
CREATE DATABASE airstrike OWNER airstrike_owner ENCODING 'UTF8' TEMPLATE template0;
REVOKE ALL ON DATABASE airstrike FROM PUBLIC;
GRANT CONNECT ON DATABASE airstrike TO airstrike_service;
```

The roles must have separate credentials. The runtime login must have no
membership in the database owner role or any role that bypasses row policies.
Keep access to other databases and administrative roles restricted at the
cluster level. Configure authenticated local sockets or verified TLS for
remote connections. Keep secrets out of command arguments, shell history and Git.

## Migrations and service credentials

Supply the owner URL through `AIRSTRIKE_MIGRATION_URL` only to
`airstrike-server migrate`. Set the restricted login in the top-level
`database_url` field in `server.toml`. The default PostgreSQL port is 5432.

```toml
database_url = "postgresql://airstrike_service@127.0.0.1:5432/airstrike"
```

The [setup guide](../../docs/start.md) covers building and starting AirStrike.
Repeat the migration step after updating the server and before serving
requests. SQLx tracks applied versions and verifies their checksums.

### Trust and storage boundaries

- The server authenticates callers. Its trusted service login sets
  `airstrike.actor_id` and `airstrike.target_id` with transaction-local
  settings. A database client with that login can choose these settings.
  Only the backend may use it. Membership policies and composite foreign
  keys prevent mixing Target rows during normal server operations.
- Listing Targets uses actor context alone. Target records, including archived
  history, require active membership. Working definitions are immutable
  snapshots with typed projections. Authors and reasons live in
  `specification.revision`. The matching `access.target_revision` records
  source and other metadata.
- Shipped Program roles and templates are release data. A Target clone keeps
  its original template and the SHA-256 digest of PostgreSQL's JSONB text
  representation. The plan compiler separately pins the released catalog.
- The server serializes mutations per Target. Leases fence scheduler
  generations. Commands reserve one key per actor, Target and operation.
  A pending response may represent a dispatched external action. Reconcile
  the action before deciding whether to repeat it.
- An opt-in Coordinator iteration binds one user message to the original
  actor, role, grant digest, Target revision and first run. Review requires
  a finished run and the same running request. The checkpoint can authorize
  one child run at the next revision with the same scope. Cancellation and
  consumption are final. The service rechecks live grants before acting.
- Plans and run history are durable. The current execution records support
  scheduling and log access. Resolving a quarantine records the owner's
  verification and preserves the original job evidence.
- Back up the database and private artifact storage together while writes are
  stopped. Include every Target in the backup. Restore into a separate
  installation first, verify artifact digests, and reconcile external work
  before enabling dispatch. Archiving preserves records and object references.

PostgreSQL documents role policies and authenticated local connections at
https://www.postgresql.org/docs/18/ddl-rowsecurity.html and
https://www.postgresql.org/docs/18/auth-peer.html

## Run history and recovery

Read `execution.run_revision` for a complete snapshot at any accepted
revision. Join the run's immutable `planning.plan` to recover the plan.
The view and replay function use the caller's Target membership. Scheduling
and restart use the current `execution.run` row directly.

Migration 0015 keeps existing snapshots intact. The append-only table
`execution.run_revision_record` stores full checkpoints at revisions 1,
17, 33 and so on, plus every terminal revision. Between checkpoints, a
delta stores changed positions in `jobs`, `assessment.cells` and
`assessment.checks` as zero-based keys. Every other field comes from that
revision. A missing array, changed length or delta as large as the full
snapshot forces a checkpoint. Recovery reads at most 15 deltas and one
checkpoint. A gap inside the required sequence raises an error.

Keep every revision when backing up or moving a run. For a complete logical
backup, run `pg_dump` and `pg_restore` under an administrator authorized to
read and restore all Targets. The two application logins are subject to row
policies. Leave `--enable-row-security` off so insufficient access raises
an error. Provision both logins on the destination before restoring the
schema, data and grants into an empty database. See
https://www.postgresql.org/docs/18/app-pgdump.html and
https://www.postgresql.org/docs/18/app-pgrestore.html

On the restored database, use a verified member session scoped to one Target.
The query below reads every historical snapshot, checks revision counts and
compares the last snapshot with the current run. Expect no rows. Repeat for
each Target.

```sql
SELECT r.id AS incomplete_history
FROM execution.run r
LEFT JOIN execution.run_revision h ON h.target_id = r.target_id AND h.run_id = r.id
WHERE r.target_id = access.target_id()
GROUP BY r.id, r.revision
HAVING count(h.snapshot) <> r.revision OR min(h.revision) <> 1 OR max(h.revision) <> r.revision
    OR bool_or(h.snapshot::text IS DISTINCT FROM (r.data - 'plan')::text)
        FILTER (WHERE h.revision = r.revision);
```

PostgreSQL describes the view permissions and binary row comparison used
to preserve JSONB numeric precision at
https://www.postgresql.org/docs/18/sql-createview.html and
https://www.postgresql.org/docs/18/functions-comparisons.html

## Human references for Judge decisions

After a run reaches a terminal state, an owner or operator can record a
reference for a provisional Judge decision in `evidence.judge_reference`.
The Judge and reviewer can each select `pass`, `fail` or `inconclusive`.
The reviewer supplies a trimmed reason of 1 to 1,024 UTF-8 bytes. The original
grade, assessment and replay stay unchanged. Members can read the history
after archival. Archiving blocks new reviews.

The combination of Target, run, assessment digest, check key, trial and attempt
identifies one history. The first reference has a null `previous_id`.
Corrections name the current reference and preserve it. Find the current
row by looking for the one with no successor. If two reviewers submit against
the same predecessor, one write succeeds. Reload the latest review before
deciding whether a further correction is needed.

## Schema development

`airstrike.sql` is the complete current schema for an empty database.
SQLx deployments use the immutable ordered files in `migrations/`. Choose
the migration command for application installations so SQLx owns its
version history. Loading the standalone SQL into the same database would
attempt to create the same objects twice.

For each schema change, update the canonical file and add the next numbered
migration. Preserve the contents of all released migrations. Keep release
lookup IDs stable. If a release changes Program roles or templates, update
the catalog seeds in both places and run the storage parity test.

## Database checks

Use a running PostgreSQL 18 or newer server and matching `psql` and `pg_dump`.
Provide empty databases with the same owner and restricted service grants
as in [setup](#existing-postgresql-installation). Each named database is
reserved for testing and retains its fixtures. Keep application data separate.

| Database | Purpose |
| --- | --- |
| `airstrike_test_canonical` | Install the canonical schema |
| `airstrike_test_migrated` | Apply migrations with upgrade fixtures and run SQL tests |
| `airstrike_test` | Exercise the Rust storage, dispatcher and HTTP tests |

Set `PGHOST`, `PGPORT` and `PGUSER` for the database owner. Defaults are
`127.0.0.1`, `5432` and `airstrike_owner`. Use a PostgreSQL password file
for the owner and `airstrike_service` if required. The checks clear inherited
application URLs and `PGPASSWORD`.

Run `backend/db/check.sh` to compare the first two schemas, permissions and
catalog seeds. Run `scripts/check.sh --postgres` for all three databases and
the Rust tests. For storage checks alone, see the
[adapter guide](../storage/README.md#run-the-storage-checks).
