#!/usr/bin/env bash
# Manage only a private AirStrike development cluster. No TCP, sudo or system service.
set +x
set -euo pipefail
umask 077
export LC_ALL=C

fail() { printf 'AirStrike PostgreSQL error. %s\n' "$*" >&2; exit 1; }

case ${1:-} in
    start|status|stop) action=$1 ;;
    *) fail 'Usage is local.sh start|status|stop' ;;
esac

root=${AIRSTRIKE_PG_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/airstrike/postgres}
[[ "$root" == /* && "$root" =~ ^[a-zA-Z0-9_./\ -]+$ && ! -L "$root" ]] ||
    fail 'Use an absolute, private path with letters, digits, underscores, dots, spaces and dashes only.'
root=$(realpath -m -- "$root")
[[ "$root" =~ ^[a-zA-Z0-9_./\ -]+$ ]] || fail 'Invalid resolved installation path.'
socket="$root/socket"
cluster="$root/data"
marker="$root/airstrike-local-v1"
[[ ${#socket} -le 88 ]] || fail 'Set AIRSTRIKE_PG_DIR to a shorter path for Unix sockets.'
for tool in flock pg_ctl; do
    command -v "$tool" >/dev/null || fail "Missing $tool in PATH."
done

if [[ ! -d "$root" ]]; then
    [[ $action == start ]] || fail 'No local cluster here.'
    mkdir -p -- "$root"
fi
[[ -O "$root" && $(stat -c '%a' "$root") == 700 ]] || fail 'Choose a directory you own with mode 0700.'

# Serialize starts, including first-time initialization. Do not pass the lock to the postmaster.
exec 9< "$root"
flock -x 9
pg_local() {
    env -i HOME="$HOME" PATH="$PATH" LC_ALL=C "$@" 9<&-
}
running() {
    pg_local pg_ctl -D "$cluster" status >/dev/null 2>&1
}
start_server() {
    pg_local pg_ctl -D "$cluster" -l "$root/postgres.log" -s -w start
}
stop_server() {
    pg_local pg_ctl -D "$cluster" -s -w -m fast stop
}
urlencode() {
    local i c
    for ((i=0; i<${#1}; i++)); do
        c=${1:i:1}
        case "$c" in
            [a-zA-Z0-9._~-]) printf '%s' "$c" ;;
            *) printf '%%%02X' "'$c" ;;
        esac
    done
}
write_url() {
    printf "export %s='postgresql://%s:%s@localhost/airstrike?host=%s&port=5432&sslmode=disable'\n" \
        "$1" "$2" "$(urlencode "$3")" "$(urlencode "$socket")" > "$4"
}

if [[ -f "$marker" && ! -L "$marker" && $(< "$marker") == "$root" ]]; then
    [[ -d "$cluster" && ! -L "$cluster" && -d "$socket" && ! -L "$socket" ]] ||
        fail 'Invalid local installation.'
    case $action in
        start) running || start_server ;;
        status) running || fail 'Cluster is stopped.' ;;
        stop)
            if running; then stop_server; fi
            printf 'Stopped private PostgreSQL at %s\n' "$root"
            exit 0 ;;
    esac
else
    [[ $action == start && -z $(find "$root" -mindepth 1 -maxdepth 1 -print -quit) ]] ||
        fail 'Refusing to operate on an unrecognized installation. Choose an empty AIRSTRIKE_PG_DIR.'
    [[ $(id -un) != dbo && $(id -un) != airstrike_service ]] ||
        fail 'The local OS account must differ from the database roles.'
    for tool in initdb psql openssl; do
        command -v "$tool" >/dev/null || fail "Missing $tool in PATH."
    done
    # Distribution builds may include a packaging suffix after the version.
    major=$(initdb --version | awk '{print int($3)}')
    [[ "$major" -ge 18 && "$major" == "$(pg_ctl --version | awk '{print int($3)}')" ]] ||
        fail 'Use matching initdb and pg_ctl binaries from PostgreSQL 18 or newer.'
    mkdir -- "$socket"
    pg_local initdb -D "$cluster" --auth-local=peer --auth-host=reject --encoding=UTF8 --no-locale >/dev/null
    cat >> "$cluster/postgresql.conf" <<CONFIG
listen_addresses = ''
port = 5432
unix_socket_directories = '$socket'
unix_socket_permissions = 0700
password_encryption = 'scram-sha-256'
CONFIG
    cat > "$cluster/pg_hba.conf" <<'CONFIG'
local airstrike dbo,airstrike_service scram-sha-256
local all dbo,airstrike_service reject
local all all peer
CONFIG
    start_server
    trap 'stop_server' EXIT
    # Secrets go through the psql environment. Keep credentials out of argv and the log.
    owner_password=${AIRSTRIKE_DBO_PASSWORD:-$(openssl rand -hex 32)}
    runtime_password=$(openssl rand -hex 32)
    (
        unset AIRSTRIKE_DBO_PASSWORD
        export owner_password runtime_password
        unset PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS PGPASSWORD PGUSER
        psql -X -q -w -v ON_ERROR_STOP=1 -h "$socket" -p 5432 -d postgres -U "$(id -un)" <<'SQL'
SET log_min_error_statement = panic;
\getenv owner_password owner_password
\getenv runtime_password runtime_password
CREATE ROLE dbo LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS PASSWORD :'owner_password';
CREATE ROLE airstrike_service LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS PASSWORD :'runtime_password';
CREATE DATABASE airstrike OWNER dbo;
REVOKE ALL ON DATABASE airstrike FROM PUBLIC;
GRANT CONNECT ON DATABASE airstrike TO airstrike_service;
SQL
    )
    write_url AIRSTRIKE_MIGRATION_URL dbo "$owner_password" "$root/migration.env"
    write_url DATABASE_URL airstrike_service "$runtime_password" "$root/runtime.env"
    printf '%s\n' "$root" > "$marker"
    trap - EXIT
fi

printf 'Private PostgreSQL is running at %s\n' "$root"
printf 'Migration environment in %s/migration.env\nService environment in %s/runtime.env\n' "$root" "$root"
