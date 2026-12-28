#!/usr/bin/env bash
# Run the real PostgreSQL integration suite with fresh, private credentials.
set +x
set -euo pipefail
umask 077
cd -- "$(dirname -- "$0")/../.."

unset DATABASE_URL AIRSTRIKE_MIGRATION_URL AIRSTRIKE_DBO_PASSWORD
unset AIRSTRIKE_TEST_DATABASE_URL AIRSTRIKE_TEST_MIGRATION_URL
unset PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS PGPASSWORD

work=$(mktemp -d "${TMPDIR:-/tmp}/airstrike-storage.XXXXXXXX")
export AIRSTRIKE_PG_DIR="$work/pg"
cleanup() {
    if [[ -f "$AIRSTRIKE_PG_DIR/airstrike-local-v1" ]]; then
        backend/db/local.sh stop || return
    fi
    if [[ -e "$AIRSTRIKE_PG_DIR/data/postmaster.pid" ]]; then
        printf 'Test PostgreSQL may still be running. Kept %s\n' "$work" >&2
        return 1
    fi
    rm -r -- "$work"
}
trap cleanup EXIT

backend/db/local.sh start
# shellcheck disable=SC1091
source "$AIRSTRIKE_PG_DIR/migration.env"
# shellcheck disable=SC1091
source "$AIRSTRIKE_PG_DIR/runtime.env"
export AIRSTRIKE_TEST_DATABASE_URL="${DATABASE_URL:?}"
export AIRSTRIKE_TEST_MIGRATION_URL="${AIRSTRIKE_MIGRATION_URL:?}"
unset DATABASE_URL AIRSTRIKE_MIGRATION_URL
cargo test --locked -p airstrike-storage --all-targets
