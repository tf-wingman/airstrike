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
