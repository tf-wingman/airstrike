#!/usr/bin/env bash
# Compare clean and upgraded installations and test the actual restricted login.
set +x
set -euo pipefail
umask 077
export LC_ALL=C
cd "$(dirname "$0")"
unset PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS PGPASSWORD
export PGHOST=${PGHOST:-127.0.0.1} PGPORT=${PGPORT:-5432} PGUSER=${PGUSER:-airstrike_owner}
work=$(mktemp -d "${TMPDIR:-/tmp}/airstrike.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT

# Check both destinations before installing either schema. Never manage a server.
for mode in canonical migrated; do
    export PGDATABASE="airstrike_test_$mode"
    psql -qXw -U airstrike_service -v ON_ERROR_STOP=1 -f tests/bootstrap.sql >/dev/null
    [[ $(psql -qXwtA -v ON_ERROR_STOP=1 -c "SELECT NOT EXISTS (
        SELECT FROM pg_namespace WHERE nspname NOT IN ('public', 'information_schema') AND nspname !~ '^pg_'
    ) AND NOT EXISTS (SELECT FROM pg_class WHERE relnamespace = 'public'::regnamespace)") == t ]] ||
        { echo "Expected an empty $PGDATABASE database." >&2; exit 1; }
done

for mode in canonical migrated; do
    export PGDATABASE="airstrike_test_$mode"
    files=(airstrike.sql)
    if [[ $mode == migrated ]]; then files=(migrations/*.sql); fi
    for file in "${files[@]}"; do
        psql -qXw -v ON_ERROR_STOP=1 -1f "$file" >/dev/null
        setup="tests/upgrades/${file##*/}"
        if [[ "$mode" == migrated && -f "$setup" ]]; then
            psql -U airstrike_service -qXw -v ON_ERROR_STOP=1 -f "$setup" >/dev/null
        fi
    done
    pg_dump --restrict-key=AirStrikeTest --schema-only > "$work/$mode.sql"
    pg_dump --restrict-key=AirStrikeTest --data-only --schema=catalog \
        >> "$work/$mode.sql"
done
diff -u "$work/canonical.sql" "$work/migrated.sql"

for file in tests/*.sql; do
    printf 'Checking %s\n' "$file"
    psql -U airstrike_service -qXw -v ON_ERROR_STOP=1 -f "$file" >/dev/null
done
printf 'Canonical schema, upgrade path, release seeds and service checks passed.\n'
