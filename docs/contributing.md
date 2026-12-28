# Contributing to AirStrike

From the repository root on Linux, choose the checks for your change.

| Command | What it verifies |
| --- | --- |
| `scripts/check.sh` | Rust formatting, Clippy with warnings denied, generated TypeScript and all Rust workspace test targets |
| `scripts/check.sh --postgres` | Adds schema and migration parity, database permissions, storage, dispatcher and HTTP integration tests |
| `scripts/check.sh --web` | Adds the Chromium worker, React tests, Prettier, TypeScript and a production SPA build |
| `scripts/check.sh --postgres --e2e` | Includes all three groups and exercises the built SPA in Chromium with fixture API responses |

The default checks work without a running AirStrike server, model credentials
or a database. Tests that require PostgreSQL return early by default. Add
`--postgres` for changes that affect persistence, recovery or the HTTP API.

## Local prerequisites

- Use a regular account, Bash, GNU coreutils, `diff`, a C compiler and linker,
  and stable Rust with `rustfmt` and `clippy`. The workspace includes the
  native desktop client. For Linux builds, have `pkg-config` and Wayland
  development files available. Launching the [desktop](../clients/desktop/)
  requires a graphical session with OpenGL.
- The [worker](../backend/workers/README.md) runs sandbox tests when
  `/usr/bin/bwrap` is installed. They require working user namespaces.
  Use a short, executable temporary directory for Unix sockets and test
  programs. Set `TMPDIR` before running the script to change it.
- For `--postgres`, put matching PostgreSQL 18 or newer tools (`initdb`,
  `pg_ctl`, `psql`, `pg_dump`), OpenSSL and `flock` on your path. The
  [database checks](../backend/db/README.md) compare a fresh schema with
  an upgraded one. Rust tests then use a separate temporary cluster.
  The script clears inherited login URLs, uses private sockets and stops
  its clusters on exit. Database checks use up to eight Rust test threads
  by default. Set `RUST_TEST_THREADS` to override that setting.
- For `--web` or `--e2e`, use Node.js LTS, npm, GNU tar and sandboxed
  Chromium. Each run uses `npm ci` in a temporary copy and leaves your
  checkout's `node_modules` and `dist` directories alone. Set
  `AIRSTRIKE_TEST_CHROMIUM` to the absolute executable path if `chromium`
  is absent from your path. The [Playwright suite](../clients/web/README.md)
  needs loopback port 5289.

## Before submitting

- Edit shared wire types in [contracts](../contracts/). Regenerate
  `clients/web/src/generated/index.ts` with the
  [TypeScript generator](../contracts/examples/typescript.rs) by running
  `cargo run --locked -p airstrike-model --example typescript -- --write`.
  Include the resulting diff with the Rust change.
- For a schema change, update `backend/db/airstrike.sql` and add a numbered
  migration. Preserve released migrations. Keep local credentials, Target
  definitions, evidence and database files outside Git.
- Include a focused regression test with each fix. Run the
  [Rust browser integration](../backend/workers/README.md#verify-the-worker),
  [isolated OpenSSH test](../backend/workers/SSH.md#verify-against-installed-openssh-on-linux)
  and [installed provider tests](../backend/providers/README.md) separately
  when changing those integrations. Each guide lists the local prerequisites.
