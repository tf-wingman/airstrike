#!/usr/bin/env bash
# Measure small, verified Echo runs using an empty airstrike_benchmark database.
set +x
set -euo pipefail
umask 077
export LC_ALL=C
cd -- "$(dirname -- "$0")/.."
fail() { printf 'AirStrike benchmark. %s\n' "$*" >&2; exit 1; }

limit=${1:-128}
[[ $# -le 1 && $limit =~ ^(8|64|128|256)$ ]] ||
    fail 'Usage is scripts/benchmark.sh [8|64|128|256] with the largest requested run size.'
for tool in cargo jq psql timeout; do
    command -v "$tool" >/dev/null || fail "Missing $tool in PATH."
done
unset DATABASE_URL AIRSTRIKE_MIGRATION_URL PGSERVICE PGSERVICEFILE PGHOSTADDR PGOPTIONS PGPASSWORD
unset AIRSTRIKE_TOKEN AIRSTRIKE_TOKEN_FILE AIRSTRIKE_CONFIG AIRSTRIKE_URL
export PGHOST=${PGHOST:-127.0.0.1} PGPORT=${PGPORT:-5432} PGUSER=${PGUSER:-airstrike_owner}
export PGDATABASE=airstrike_benchmark
query() { psql -XqwtA -v ON_ERROR_STOP=1 "$@"; }
[[ $(query -c "SELECT current_database() = 'airstrike_benchmark' AND NOT EXISTS (
    SELECT FROM pg_namespace WHERE nspname NOT IN ('public', 'information_schema') AND nspname !~ '^pg_'
) AND NOT EXISTS (SELECT FROM pg_class WHERE relnamespace = 'public'::regnamespace)") == t ]] ||
    fail 'Provide an empty airstrike_benchmark database.'
base=$(realpath -e -- "${TMPDIR:-/tmp}")
parent=$base
while [[ $parent != / ]]; do
    [[ ! -e $parent/.git ]] || fail 'Choose a TMPDIR outside Git.'
    parent=$(dirname -- "$parent")
done
cargo build --locked --release -p airstrike-server --bin airstrike-server -p airstrike-sdk --bin airstrike
bin=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.target_directory')/release

work=$(mktemp -d "$base/airstrike-bench.XXXXXXXX")
export AIRSTRIKE_CONFIG="$work/config/server.toml" AIRSTRIKE_TOKEN_FILE="$work/config/token"
export NO_PROXY=127.0.0.1 no_proxy=127.0.0.1
pid=
cleanup() {
    if [[ -n $pid ]]; then
        kill -TERM "$pid" 2>/dev/null || true
        wait "$pid" || true
    fi
    rm -rf -- "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
"$bin/airstrike-server" init --data-dir "$work/state" >&2
sed -i 's/^listen = .*/listen = "127.0.0.1:0"/' "$AIRSTRIKE_CONFIG"
grep -Fxq 'listen = "127.0.0.1:0"' "$AIRSTRIKE_CONFIG" || fail 'Failed to request a private port.'
AIRSTRIKE_MIGRATION_URL=postgresql:///airstrike_benchmark "$bin/airstrike-server" migrate >&2
DATABASE_URL="postgresql:///airstrike_benchmark?user=airstrike_service" \
    "$bin/airstrike-server" serve > "$work/server.log" 2>&1 &
pid=$!
for ((i=0; i<200; i++)); do
    url=$(sed -nE 's|^AirStrike listening on (http://127\.0\.0\.1:[0-9]+)$|\1|p' "$work/server.log")
    [[ -z $url ]] || break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.05
done
[[ -n $url ]] || { cat "$work/server.log" >&2; fail 'HTTP service failed to start.'; }
export AIRSTRIKE_URL="$url"
client() { timeout 180 "$bin/airstrike" "$@"; }

client create 'Echo benchmark' > "$work/target"
target=$(jq -er .id "$work/target")
revision=$(jq -er .revision "$work/target")
echo 'cases,run_ms,cli_ms,worker_ms,revisions,snapshot_bytes,wal_bytes'
for n in 8 64 128 256; do
    ((n <= limit)) || break
    jq -n --argjson n "$n" '
        [range(0;$n) | "item-" + tostring] as $keys | {
          hosts: [{key:"local",binding:"local",test:true,parallelism:8}],
          actions: [{key:"read"}],
          behaviors: [$keys[] | {key:.,action:"read",check:{field:"stdout",value:.}}],
          cases: [$keys[] | {key:.,steps:[{key:"read",action:"read",behaviors:[.],
                                            task:{kind:"echo",text:.,delay_ms:0}}]}]
        }' > "$work/definition"
    revision=$(client import "$target" "$work/definition" --revision "$revision" \
        --reason "Benchmark $n Echo cases" | jq -er .target.revision)
    client preview "$target" > "$work/plan"
    jq -e --argjson n "$n" '(.truncated == false) and (.assignments | length == $n)' \
        "$work/plan" >/dev/null || fail 'Unexpected preview.'

    before=$(query -c 'SELECT pg_current_wal_insert_lsn()')
    started=$(date +%s%3N)
    run=$(client start "$target" --plan "$work/plan" | jq -er .id)
    client run "$target" "$run" --check > "$work/result"
    elapsed=$(( $(date +%s%3N) - started ))
    stats=$(query -F, -v run="$run" -v before="$before" <<'SQL'
-- Measure the stored payload even when run_revision reconstructs full snapshots.
SELECT coalesce(to_regclass('execution.run_revision_record'),
                'execution.run_revision'::regclass) AS history \gset
SELECT count(*), sum(pg_column_size(snapshot)),
       pg_wal_lsn_diff(pg_current_wal_insert_lsn(), :'before'::pg_lsn)
FROM :history WHERE run_id = :'run'
HAVING count(*) > 0;
SQL
)
    [[ -n $stats ]] || fail 'Missing run revisions.'
    jq -e --argjson n "$n" --argjson revisions "${stats%%,*}" '
        .revision == $revisions and .status == "finished" and .assessment.verdict == "pass" and
        (.assessment.checks | length == $n) and (.jobs | length == $n) and
        all(.assessment.checks[]; .verdict == "pass") and
        all(.jobs[]; .status == "finished" and (.trials | length == 1) and
            (.trials[0].attempts | length == 1) and
            (.trials[0].attempts[0].observations | length == 1))
    ' "$work/result" >/dev/null || fail 'Unexpected run evidence.'
    client replay "$target" "$run" | jq -e --slurpfile result "$work/result" \
        '. == $result[0].assessment' >/dev/null || fail 'Replay differs from the saved assessment.'
    worker_ms=$(jq -er '[.jobs[].trials[].attempts[].observations[].duration_ms] | add' "$work/result")
    created=$(date -d "$(jq -er .created_at "$work/result")" +%s%3N)
    finished=$(date -d "$(jq -er .finished_at "$work/result")" +%s%3N)
    echo "$n,$((finished - created)),$elapsed,$worker_ms,$stats"
done
