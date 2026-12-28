# Recover a local AirStrike installation

Use this drill for the [local setup](start.md) with its original database
roles and `config/`, `state/` and `postgres/` under one `AIRSTRIKE_HOME`.
The backup covers **all Targets together**, including archived ones.
Restoring into a new directory lets you test an AirStrike upgrade while
keeping the original intact.

Use the [local prerequisites](start.md#start-from-source) plus GNU tar,
`pg_dump` and `pg_restore` matching your server. Run the blocks in order
from the checkout in a fresh Bash shell. Keep the backup and restore on
private, encrypted storage outside Git and web roots. The files contain
login tokens, grants, conversations and evidence. Protect any external
worker journals, source snapshots and provider credentials separately.

## Capture one point in time

Finish runs and Agent turns. Stop the AirStrike server with **Ctrl+C**.
Leave PostgreSQL running. Keep all writers, including configuration editors
and external workers, stopped throughout the copy. PostgreSQL can
snapshot its database, but it cannot freeze files held outside the database.

Set `AIRSTRIKE_HOME` if you chose a custom location. Set `vault` to an
existing, private backup directory **outside** that installation. The
state lock below fails if the server still owns the directory. The local
account uses PostgreSQL peer access to include every Target. Use this
drill once you have at least one Target with a configured owner.

```bash
set +x
set -euo pipefail
umask 077
unset PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS PGPASSWORD
unset DATABASE_URL AIRSTRIKE_MIGRATION_URL AIRSTRIKE_DBO_PASSWORD
unset AIRSTRIKE_TOKEN AIRSTRIKE_TOKEN_FILE AIRSTRIKE_CONFIG AIRSTRIKE_PG_DIR
home=${AIRSTRIKE_HOME:-${XDG_STATE_HOME:-$HOME/.local/state}/airstrike}
AIRSTRIKE_PG_DIR="$home/postgres" backend/db/local.sh status
: "${vault:?Set vault to an absolute backup directory}"
backup=$(mktemp -d "$vault/airstrike.XXXXXXXX")
(
    exec 9< "$home/state"
    flock -n 9
    db=(-w -h "$home/postgres/socket" -p 5432 -U "$(id -un)" -d airstrike)
    psql -XqAt -v ON_ERROR_STOP=1 "${db[@]}" > "$backup/counts.json" <<'SQL'
SELECT json_build_object(
    'targets', (SELECT count(*) FROM access.target),
    'runs', (SELECT count(*) FROM execution.run),
    'revisions', (SELECT count(*) FROM execution.run_revision),
    'artifacts', count(*),
    'bytes', coalesce(sum(size_bytes), 0)
) FROM evidence.object_version;
SQL
    pg_dump "${db[@]}" -Fc -f "$backup/airstrike.dump"
    tar -C "$home" -cf "$backup/private.tar" config state
    cd "$backup"
    sha256sum counts.json airstrike.dump private.tar > SHA256SUMS
)
printf 'Keep this backup directory private. %s\n' "$backup"
```

Keep the whole directory, including its checksums, in trusted storage.
The checksums detect accidental damage. They cannot authenticate a copy
from an unknown source. Restoring a database can execute SQL with
administrator privileges. Only restore backups you trust.

This logical backup excludes cluster roles, physical data files and
write-ahead logs. Recovery to an arbitrary later time also requires
coordinated file snapshots and a separate PostgreSQL recovery plan. See
https://www.postgresql.org/docs/18/app-pgdump.html and
https://www.postgresql.org/docs/18/continuous-archiving.html

## Restore without starting the API

Check out the intended AirStrike release. Set `parent` to a short absolute
path to a private directory outside Git, without symlinks. Use `backup`
from the previous step. Keep the source installation offline. Avoid
`scripts/local.sh` during the drill because it can dispatch work.

```bash
: "${parent:?Set parent to a short private directory}"
cargo build --locked -p airstrike-server --bin airstrike-server
bin=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.target_directory')/debug
server="$bin/airstrike-server"
(cd "$backup" && sha256sum --check SHA256SUMS)
restored=$(mktemp -d "$parent/restored.XXXXXXXX")
export AIRSTRIKE_PG_DIR="$restored/postgres"
backend/db/local.sh start
pg_restore -w -h "$AIRSTRIKE_PG_DIR/socket" -p 5432 -U "$(id -un)" \
    -d airstrike --single-transaction --exit-on-error "$backup/airstrike.dump"
tar -C "$restored" -xpf "$backup/private.tar" --no-same-owner
export AIRSTRIKE_CONFIG="$restored/config/server.toml"
printf 'Restored to %s\n' "$restored"
```

The local helper creates fresh passwords for both database roles and an
empty `airstrike` database. Restore only into a fresh cluster before
migrations. Keep its `postgres/` path marker and connection files intact.
See https://www.postgresql.org/docs/18/app-pgrestore.html

## Upgrade and verify the copy

The restored configuration still points at the original state. For a
generated `server.toml`, the following changes only its top-level
`data_dir`. Check the printed path before continuing.

```bash
sed -i -e "s|^data_dir = .*|data_dir = \"$restored/state\"|" "$AIRSTRIKE_CONFIG"
grep -Fx "data_dir = \"$restored/state\"" "$AIRSTRIKE_CONFIG"
```

Run migrations with the fresh owner login. Verify with the restricted
service login. No workers, HTTP listener or model calls are needed.

```bash
(
    source "$AIRSTRIKE_PG_DIR/migration.env"
    "$server" migrate
)
(
    source "$AIRSTRIKE_PG_DIR/runtime.env"
    "$server" verify --history > "$restored/verified.json"
)
cat "$restored/verified.json"
jq -e --slurpfile expected "$backup/counts.json" \
    '{targets, runs, revisions, artifacts, bytes} == $expected[0]' "$restored/verified.json"
```

Expect `true`. The verifier checks every recorded revision, replays the
latest assessments and validates registered file sizes and SHA-256 digests.
Only Targets with a configured owner are visible. Comparing totals with
the independent database counts catches missing Targets. A failed product
check can replay successfully. A damaged attachment fails verification.

## Check outstanding work before any restart

Investigate nonzero `open_runs`, `quarantined_jobs` or `unregistered`
counts. Preserve unregistered objects until you reconcile them against
worker receipts. Check pending actions on the restored database too.

```bash
psql -X -v ON_ERROR_STOP=1 -w -h "$AIRSTRIKE_PG_DIR/socket" -p 5432 \
    -U "$(id -un)" -d airstrike <<'SQL'
SELECT
    (SELECT count(*) FROM audit.command WHERE response IS NULL) AS pending_commands,
    (SELECT count(*) FROM agent.message
        WHERE status IN ('queued', 'running', 'uncertain')) AS unsettled_messages,
    (SELECT count(*) FROM agent.iteration
        WHERE phase IN ('waiting', 'reviewing')) AS pending_iterations,
    (SELECT count(*) FROM recovery.incident
        WHERE status IN ('investigating', 'awaiting_approval', 'approved')) AS pending_recovery;
SQL
```

If verification fails, keep the API stopped and preserve the backup.
After a drill, stop only the restored cluster. Use the new path from the
restore output if you opened a new shell.

```bash
AIRSTRIKE_PG_DIR="$restored/postgres" backend/db/local.sh stop
```

For a real recovery, keep the old installation offline. Review Host
identities, worker journals, provider threads and
[recovery decisions](recovery.md) before allowing dispatch. A command
might have taken effect outside the backup. A zero count cannot establish
what happened after capture. Never run two dispatchers against the same
Hosts. Review login tokens, absolute paths, worker and provider grants,
then run `"$server" check`. Only after reconciliation, run
`export AIRSTRIKE_HOME="$restored"` and follow the
[restart guide](start.md#stop-restart-and-update).
