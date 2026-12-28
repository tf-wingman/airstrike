#!/usr/bin/env bash
# Run the contributor checks without sending any requests to a live Target.
set +x
set -euo pipefail
TMPDIR=$(realpath -e -- "${TMPDIR:-/tmp}")
export TMPDIR
cd -- "$(dirname -- "$0")/.."

usage() {
    cat <<'HELP'
Usage: scripts/check.sh [--postgres] [--web] [--e2e]
  Default      Rust formatting, Clippy, generated TypeScript and workspace tests
  --postgres   Compare database schemas and run database tests on temporary clusters
  --web        Install in a temporary copy, test the SPA and Chromium worker, build the SPA
  --e2e        Include --web and run the SPA Playwright suite on loopback port 5289
HELP
}

postgres=false web=false e2e=false
for option in "$@"; do
    case "$option" in
        --postgres) postgres=true ;;
        --web) web=true ;;
        --e2e) web=true e2e=true ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

# Never inherit a development, production or test database login.
unset DATABASE_URL AIRSTRIKE_MIGRATION_URL AIRSTRIKE_DBO_PASSWORD AIRSTRIKE_PG_DIR
unset AIRSTRIKE_TEST_DATABASE_URL AIRSTRIKE_TEST_MIGRATION_URL
unset PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS PGPASSWORD
unset AIRSTRIKE_CONFIG AIRSTRIKE_HOME AIRSTRIKE_TOKEN AIRSTRIKE_TOKEN_FILE AIRSTRIKE_URL

if "$web"; then
    browser=${AIRSTRIKE_TEST_CHROMIUM:-${AIRSTRIKE_CHROMIUM:-$(command -v chromium || true)}}
    if [[ $browser != /* || ! -x $browser || -d $browser ]]; then
        echo 'Set AIRSTRIKE_TEST_CHROMIUM to the absolute Chromium executable path.' >&2
        exit 1
    fi
fi

cleanup_postgres() {
    if [[ -f "$AIRSTRIKE_PG_DIR/airstrike-local-v1" ]]; then
        backend/db/local.sh stop || return 1
    fi
    if [[ -e "$AIRSTRIKE_PG_DIR/data/postmaster.pid" ]]; then
        echo "PostgreSQL may still be running. Kept $1" >&2
        return 1
    fi
    rm -r -- "$1"
}

run_rust_tests() (
    if "$postgres"; then
        backend/db/check.sh
        work=$(mktemp -d "$TMPDIR/airstrike-check.XXXXXXXX")
        export AIRSTRIKE_PG_DIR="$work/pg"
        trap 'cleanup_postgres "$work"' EXIT
        backend/db/local.sh start
        # shellcheck disable=SC1091
        source "$AIRSTRIKE_PG_DIR/migration.env"
        # shellcheck disable=SC1091
        source "$AIRSTRIKE_PG_DIR/runtime.env"
        export AIRSTRIKE_TEST_DATABASE_URL="${DATABASE_URL:?}"
        export AIRSTRIKE_TEST_MIGRATION_URL="${AIRSTRIKE_MIGRATION_URL:?}"
        unset DATABASE_URL AIRSTRIKE_MIGRATION_URL
        # Each integration test may open several connections. Using every CPU
        # on large build hosts exhausts a stock PostgreSQL cluster.
        export RUST_TEST_THREADS="${RUST_TEST_THREADS:-8}"
    else
        echo 'Database tests are inactive. Use --postgres for a disposable cluster.'
    fi
    cargo test --workspace --locked --all-targets
)

run_web_tests() (
    work=$(mktemp -d "$TMPDIR/airstrike-web.XXXXXXXX")
    trap 'rm -r -- "$work"' EXIT
    # npm ci replaces node_modules. Keep both dependency trees and all
    # generated assets away from the contributor's checkout.
    tar --exclude=node_modules --exclude=dist --exclude=coverage \
        --exclude=test-results --exclude=playwright-report \
        --exclude='.env*' --exclude=.npmrc \
        -cf - clients/web backend/workers/browser assets/airstrike.svg |
        tar -C "$work" -xf -
    export AIRSTRIKE_CHROMIUM="$browser" AIRSTRIKE_TEST_CHROMIUM="$browser"
    cd "$work/backend/workers/browser"
    npm ci --ignore-scripts --no-audit --no-fund
    # Use a short path to this private copy. Chromium's Unix socket must
    # fit even when the cancellation test adds its own temporary directory.
    TMPDIR=/proc/self/cwd npm test
    cd "$work/clients/web"
    npm ci --ignore-scripts --no-audit --no-fund
    npm test
    npm run format:check
    if "$e2e"; then
        npm run test:e2e
    else
        npm run build
    fi
)

cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo run -q --locked -p airstrike-model --example typescript |
    diff -u clients/web/src/generated/index.ts -
run_rust_tests
if "$web"; then run_web_tests; fi
echo 'All selected AirStrike checks passed.'
