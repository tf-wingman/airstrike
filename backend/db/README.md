# PostgreSQL for AirStrike

## Private development database

Run as your regular Linux account with PostgreSQL 18 or newer, Bash,
OpenSSL, coreutils and flock in PATH. From the repository root run

```bash
export AIRSTRIKE_PG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/airstrike/postgres"
backend/db/local.sh start
backend/db/local.sh status
```

The default shown above works without exporting a variable. Choose a new,
short absolute path outside the repository if the socket path would be too
long. Use the same directory for every command. The script only manages
installations it created and marked. Each has a private Unix socket, no TCP
listener, and an `airstrike` database. Its two database logins use SCRAM.
The local OS account retains peer access for cluster administration.

The first start generates random passwords. To supply your own migration
password for a new cluster, use a private shell with tracing disabled.

```bash
read -rs -p 'Local dbo password ' AIRSTRIKE_DBO_PASSWORD
AIRSTRIKE_DBO_PASSWORD="$AIRSTRIKE_DBO_PASSWORD" backend/db/local.sh start
unset AIRSTRIKE_DBO_PASSWORD
```

Keep the directory private. The files `migration.env` and `runtime.env`
contain credentials and must stay out of Git, logs and client environments.
Source the migration file in a subshell for the migration command only.
It exports `AIRSTRIKE_MIGRATION_URL` for the database owner `dbo`. Source
`runtime.env` in the service shell to set `DATABASE_URL` for the restricted
`airstrike_service` login. Repeated starts preserve both data and credentials.

After shutting down the application, run `backend/db/local.sh stop`.
This leaves the data on disk. If initial setup is interrupted, examine
`postgres.log` in that directory and use a new empty directory to retry.

## Migrations and service credentials

With the development directory exported as above, apply the embedded migrations
and load the restricted URL in the shell that will start the server.

```bash
(
    source "$AIRSTRIKE_PG_DIR/migration.env"
    cargo run --locked -p airstrike-server -- migrate
)
source "$AIRSTRIKE_PG_DIR/runtime.env"
```

Rerun the migration command after updating the server and before accepting
requests. SQLx tracks the applied versions and verifies checksums. Keep the
migration environment separate from the long-running server process. Never
forward either database login to clients, model providers or test workers.

### Existing PostgreSQL installation

Use a dedicated UTF-8 database on PostgreSQL 18 or later. Have the cluster
administrator provision an owner and a separate login named
`airstrike_service` **before running migrations**. Each migration grants
only the permissions its runtime queries require. With a fresh cluster, an
administrator can use the following commands in `psql`. Skip role creation
and password changes for any existing, appropriately restricted accounts.

```sql
CREATE ROLE dbo LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
CREATE ROLE airstrike_service LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
\password dbo
\password airstrike_service
CREATE DATABASE airstrike OWNER dbo ENCODING 'UTF8' TEMPLATE template0;
REVOKE ALL ON DATABASE airstrike FROM PUBLIC;
GRANT CONNECT ON DATABASE airstrike TO airstrike_service;
```

The roles must have separate credentials. The runtime login must have no
membership in the database owner role or any role that bypasses row policies.
Keep access to other databases and administrative roles restricted at the
cluster level. Configure authenticated local sockets or verified TLS for
remote connections. Supply the owner URL through `AIRSTRIKE_MIGRATION_URL`
to the migration command, and the runtime URL through `DATABASE_URL` to
the service. Keep secrets out of command arguments, shell history and Git.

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

From the repository root, run

```bash
backend/db/check.sh
backend/storage/check.sh
```

The first script creates two disposable private clusters. It compares schema
dumps, including policies, grants and catalog seeds, after a clean install
and an upgrade containing live fixture data. It then checks invariants with
the actual restricted login. The second script runs the Rust storage tests
against a separate disposable cluster, including concurrent requests and
the compiled Program catalog. Both use `TMPDIR` for temporary files.
