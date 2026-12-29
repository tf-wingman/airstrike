# Back up and recover an AirStrike installation

AirStrike uses the PostgreSQL database selected in `server.toml`. A full
backup covers **all Targets together**, including archived ones. It also
needs the private configuration, evidence and any external dependencies.
Use PostgreSQL tools that match the running server.

## Capture one point in time

1. Finish runs and Agent turns. Stop AirStrike, configuration editors and
   workers that can write to this installation. Leave PostgreSQL running.
2. Use your existing PostgreSQL backup process or `pg_dump` with the
   database owner. A service login subject to row security cannot export
   every Target. Use a password file or your normal PostgreSQL authentication.
3. At the same time, copy the configuration directory, token files and
   the complete `data_dir` named by `server.toml`. Include worker journals,
   source snapshots, TLS keys and dedicated provider credentials stored
   elsewhere. Preserve ownership, permissions and symbolic links.
4. Record the database and release versions, Target and Run counts and file
   checksums. Keep the backup in protected storage outside Git and web roots.

For a [shared Codex login](../backend/providers/README.md#reuse-an-existing-codex-login-on-unix),
the Target's provider directory contains links to `auth.json`, `auth.lock`
and `auth.json.lock` in the operator's login directory. Inactive grant
directories can also contain these links. Following them during backup
could copy the operator's credentials into the archive.

For the [local setup](start.md), an example logical export is

```bash
umask 077
pg_dump -h 127.0.0.1 -p 5432 -U airstrike_owner -d airstrike -Fc -f airstrike.dump
```

Choose a new output path. A logical export excludes cluster roles and
write-ahead logs. For point-in-time recovery, coordinate PostgreSQL recovery
with matching file snapshots. See https://www.postgresql.org/docs/18/app-pgdump.html
and https://www.postgresql.org/docs/18/continuous-archiving.html

## Restore without starting the API

Only restore trusted backups. A database dump can contain executable SQL.
Have the administrator provision a separate empty database on a running
PostgreSQL server with the [owner and service roles](../backend/db/README.md).
Use a distinct name such as `airstrike_restore`. Restore before migrating.

```bash
pg_restore -h 127.0.0.1 -p 5432 -U airstrike_owner -d airstrike_restore \
  --single-transaction --exit-on-error airstrike.dump
```

Restore the files to a separate private path. Edit the copy of
`server.toml` so `database_url` points to the restored database and
`data_dir` points to the restored state. Check any other absolute paths.
See https://www.postgresql.org/docs/18/app-pgrestore.html

Review each `codex_login_home` grant before checking the copy. Absolute
links may still point to a live account. To disconnect Codex on the copy,
remove both `codex_login_home` and `codex_binary`. Disable `auto_investigate`
if this leaves the Target without a provider. To reconnect, authorize the
intended operator login separately. Changing its path starts a separate
provider workspace.

## Upgrade and verify the copy

Set `AIRSTRIKE_CONFIG` to the restored TOML file. Supply the owner URL for
the **restore database** to `airstrike-server migrate` using
`AIRSTRIKE_MIGRATION_URL` only for that command. With the API stopped, run

```bash
airstrike-server check
airstrike-server verify --history
```

Compare Target, Run, revision, artifact and byte counts with the original.
The verifier checks registered evidence and reconstructs recorded decisions
without dispatch. Only Targets with a configured owner are visible.

## Check outstanding work before any restart

Investigate nonzero `open_runs`, `quarantined_jobs` or `unregistered` counts.
Preserve unregistered objects until reconciled against worker receipts.
As the owner, check pending actions on the restored database.

```sql
SELECT
    (SELECT count(*) FROM audit.command WHERE response IS NULL) AS pending_commands,
    (SELECT count(*) FROM agent.message
        WHERE status IN ('queued', 'running', 'uncertain')) AS unsettled_messages,
    (SELECT count(*) FROM agent.iteration
        WHERE phase IN ('waiting', 'reviewing')) AS pending_iterations,
    (SELECT count(*) FROM recovery.incident
        WHERE status IN ('investigating', 'awaiting_approval', 'approved')) AS pending_recovery;
```

Keep the API stopped until external effects have been reconciled and the
intended Hosts, grants and provider credentials have been revalidated.
Follow the [restart guide](start.md#stop-restart-and-update) for the chosen
installation. Never run both copies against the same resources.
