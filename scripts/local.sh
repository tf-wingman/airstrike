#!/usr/bin/env bash
# Bring up a local development installation from a source checkout.
set +x
set -euo pipefail
umask 077

fail() { printf 'AirStrike local setup. %s\n' "$*" >&2; exit 1; }
cd -- "$(dirname -- "$0")/.."
action=${1:-start}
case "$action" in
    start|setup|serve|verify|stop-db) [[ $# -le 1 ]] || fail 'Too many arguments.' ;;
    cli) shift ;;
    *) fail 'Usage is scripts/local.sh [start|setup|serve|verify|stop-db|cli ...]' ;;
esac

# Never forward database credentials to package or build tools.
unset DATABASE_URL AIRSTRIKE_MIGRATION_URL AIRSTRIKE_DBO_PASSWORD PGPASSWORD
unset AIRSTRIKE_TOKEN AIRSTRIKE_TOKEN_FILE
home=${AIRSTRIKE_HOME:-${XDG_STATE_HOME:-$HOME/.local/state}/airstrike}
[[ $home == /* && $home == "$(realpath -m -- "$home")" && $home != / ]] ||
    fail 'Choose a short, absolute AIRSTRIKE_HOME without symbolic links.'
parent=$home
while [[ $parent != / ]]; do
    [[ ! -e "$parent/.git" ]] || fail 'Choose an AIRSTRIKE_HOME outside Git.'
    parent=$(dirname -- "$parent")
done
if [[ -e $home ]]; then
    [[ -d $home && -O $home && $(stat -c '%a' -- "$home") == 700 ]] ||
        fail 'Choose an AIRSTRIKE_HOME directory you own with mode 0700.'
fi
export AIRSTRIKE_CONFIG="$home/config/server.toml"
export AIRSTRIKE_PG_DIR="$home/postgres"
if [[ $action != cli && -d $home/state ]]; then
    # Stop before replacing the web bundle or shutting down a live database.
    # The server and migrator also hold their own PostgreSQL ownership lock.
    exec 8< "$home/state"
    flock -n 8 || fail 'Stop the service or finish verification before changing this installation.'
fi
if [[ $action == stop-db ]]; then
    exec backend/db/local.sh stop
fi

for tool in cargo jq; do
    command -v "$tool" >/dev/null || fail "Missing $tool in PATH."
done
bin=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.target_directory')/debug
if [[ $action == cli ]]; then
    [[ -x "$bin/airstrike" ]] || fail 'Run scripts/local.sh setup first.'
    export AIRSTRIKE_TOKEN_FILE="$home/config/token"
    exec "$bin/airstrike" "$@"
fi

if [[ $action == start || $action == setup ]]; then
    for tool in npm node openssl pg_ctl psql initdb flock; do
        command -v "$tool" >/dev/null || fail "Missing $tool in PATH."
    done
    npm --prefix clients/web ci --ignore-scripts --no-audit --no-fund
    npm --prefix clients/web run build
    cargo build --locked -p airstrike-server -p airstrike-sdk --bins
    if [[ ! -e $AIRSTRIKE_CONFIG ]]; then
        "$bin/airstrike-server" init --web-dir clients/web/dist --data-dir "$home/state"
    fi
fi

[[ -x "$bin/airstrike-server" && -f $AIRSTRIKE_CONFIG ]] ||
    fail 'Run scripts/local.sh setup first.'
if [[ $action == verify ]]; then
    [[ -f "$AIRSTRIKE_PG_DIR/airstrike-local-v1" && -d "$home/state/objects" ]] ||
        fail 'Verification requires an existing local database and evidence directory.'
else
    "$bin/airstrike-server" check
fi
# Do not let the PostgreSQL server inherit this lock.
exec 8<&-
if [[ $action == verify ]]; then
    backend/db/local.sh start >&2
    # shellcheck disable=SC1091
    source "$AIRSTRIKE_PG_DIR/runtime.env"
    exec "$bin/airstrike-server" verify --history
fi
backend/db/local.sh start
if [[ $action != serve ]]; then
    (
        # shellcheck disable=SC1091
        source "$AIRSTRIKE_PG_DIR/migration.env"
        exec "$bin/airstrike-server" migrate
    )
fi
printf 'Private login token in %s/config/token\n' "$home"
if [[ $action != setup ]]; then
    # shellcheck disable=SC1091
    source "$AIRSTRIKE_PG_DIR/runtime.env"
    exec "$bin/airstrike-server" serve
fi
