#!/usr/bin/env bash
# Compare clean and upgraded installations and test the actual restricted login.
set +x
set -euo pipefail
umask 077
export LC_ALL=C
cd "$(dirname "$0")"
unset AIRSTRIKE_DBO_PASSWORD
work=$(mktemp -d "${TMPDIR:-/tmp}/airstrike.XXXXXXXX")
export AIRSTRIKE_PG_DIR
cleanup() {
    for dir in "$work"/{canonical,migrated,unmanaged}; do
        if [[ -f "$dir/airstrike-local-v1" ]]; then
            AIRSTRIKE_PG_DIR="$dir" ./local.sh stop || return 1
        fi
        # A timed-out first start can leave a postmaster before the marker exists.
        if [[ -e "$dir/data/postmaster.pid" ]]; then
            printf 'PostgreSQL may still be running. Kept %s\n' "$work" >&2
            return 1
        fi
    done
    rm -r -- "$work"
}
trap cleanup EXIT

# Generated passwords are random hex. Never send an environment URL via argv.
private_pg() {
    local role=$1 url=$2
    shift 2
    local secret=${url#*://*:}
    secret=${secret%%@*}
    [[ "$secret" =~ ^[0-9a-f]{64}$ ]] || return 1
    (
        unset PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS
        export PGHOST="$AIRSTRIKE_PG_DIR/socket" PGPORT=5432 PGDATABASE=airstrike PGUSER="$role" PGPASSWORD="$secret"
        "$@"
    )
}

# Never initialize over a nonempty directory that lacks our installation marker.
mkdir "$work/unmanaged"
touch "$work/unmanaged/sentinel"
if AIRSTRIKE_PG_DIR="$work/unmanaged" ./local.sh start >/dev/null 2>&1; then
    printf 'Unexpectedly initialized an unmanaged directory.\n' >&2
    exit 1
fi
[[ -f "$work/unmanaged/sentinel" && ! -d "$work/unmanaged/data" ]]

for mode in canonical migrated; do
    AIRSTRIKE_PG_DIR="$work/$mode"
    if [[ $mode == canonical ]]; then
        supplied=$(openssl rand -hex 32)
        AIRSTRIKE_DBO_PASSWORD="$supplied" ./local.sh start
    else
        ./local.sh start
    fi
    # shellcheck disable=SC1091
    source "$AIRSTRIKE_PG_DIR/migration.env"
    # shellcheck disable=SC1091
    source "$AIRSTRIKE_PG_DIR/runtime.env"
    if [[ $mode == canonical ]]; then
        [[ "$AIRSTRIKE_MIGRATION_URL" == *":$supplied@"* && "$DATABASE_URL" != *":$supplied@"* ]]
        unset supplied
        for file in runtime.env migration.env; do
            [[ $(stat -c '%a' "$AIRSTRIKE_PG_DIR/$file") == 600 ]]
        done
        # Repeated starts and a full restart must preserve the original credentials.
        ./local.sh start >/dev/null
        ./local.sh stop >/dev/null
        ./local.sh start >/dev/null
        ./local.sh status >/dev/null
        private_pg airstrike_service "$DATABASE_URL" psql -qXw -v ON_ERROR_STOP=1 -f tests/bootstrap.sql >/dev/null
    fi
    files=(airstrike.sql)
    if [[ $mode == migrated ]]; then files=(migrations/*.sql); fi
    for file in "${files[@]}"; do
        private_pg dbo "$AIRSTRIKE_MIGRATION_URL" psql -qXw -v ON_ERROR_STOP=1 -1f "$file" >/dev/null
        setup="tests/upgrades/${file##*/}"
        if [[ "$mode" == migrated && -f "$setup" ]]; then
            private_pg airstrike_service "$DATABASE_URL" psql -qXw -v ON_ERROR_STOP=1 -f "$setup" >/dev/null
        fi
    done
    private_pg dbo "$AIRSTRIKE_MIGRATION_URL" pg_dump --restrict-key=AirStrikeTest --schema-only > "$work/$mode.sql"
    private_pg dbo "$AIRSTRIKE_MIGRATION_URL" pg_dump --restrict-key=AirStrikeTest --data-only --schema=catalog \
        >> "$work/$mode.sql"
done
diff -u "$work/canonical.sql" "$work/migrated.sql"

for file in tests/*.sql; do
    printf 'Checking %s\n' "$file"
    private_pg airstrike_service "$DATABASE_URL" psql -qXw -v ON_ERROR_STOP=1 -f "$file" >/dev/null
done
printf 'Canonical schema, upgrade path, release seeds and service checks passed.\n'
