# Run AirStrike locally

Launch the web client and the Rust server, run two checks, then inspect
their evidence. The first run uses a local worker with no model, SSH
connection or external service.

## Start from source

Use a regular Linux account with Git, stable Rust and Cargo, a C linker,
Node.js LTS with npm, PostgreSQL 18 or newer, Bash, coreutils, OpenSSL,
`flock` and `jq`. Put matching `initdb`, `pg_ctl` and `psql` binaries in
`PATH`. On systems with split PostgreSQL packages the server tools may be
in `/usr/lib/postgresql/18/bin`.

```bash
git clone https://github.com/tf-wingman/airstrike.git
cd airstrike
scripts/local.sh
```

Open http://127.0.0.1:8484 and paste the token from the **private file**
whose path the terminal prints. Treat it as an administrator credential.
Keep the server running and use a second terminal in the checkout for the
remaining commands.

The script builds the React client and the server and CLI with their lockfiles.
It creates a private PostgreSQL cluster on a Unix socket, applies migrations
as `dbo`, then serves the API with the restricted `airstrike_service` login.
It leaves your system PostgreSQL instance alone.

**Private state** lives in `${XDG_STATE_HOME:-$HOME/.local/state}/airstrike`.
To choose another location, export `AIRSTRIKE_HOME` in both terminals before
starting. Use a short absolute path outside any Git checkout, without symlinks.
AirStrike creates new directories with mode `0700`. This is also useful when
your home directory is itself a checkout.

## Run the viewer Campaign

From the checkout, preview a sample Target and start the exact plan you
reviewed. The local Host must be available. This example uses fixed
application responses so you can repeat it offline.

```bash
export AIRSTRIKE_HOME="${AIRSTRIKE_HOME:-${XDG_STATE_HOME:-$HOME/.local/state}/airstrike}"
export AIRSTRIKE_TOKEN_FILE="$AIRSTRIKE_HOME/config/token"
export PATH="$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.target_directory')/debug:$PATH"
airstrike me
```

Follow the [two-minute tour](../examples/README.md) to create the Target,
run the Campaign and introduce an intentional failure. The tour ends by
releasing its Host. You can also run `scripts/local.sh cli targets` from
the checkout without changing `PATH`.

1. In the browser, open **Document checks**. In **Action matrix**, compare
   the viewer's save and reopen checks with the missing editor audit check.
2. In **Runs**, open the viewer job and inspect the step logs. A refusal is
   correct for the viewer. Reopening verifies whether the file changed.
3. In **Results**, replay the first run after the simulated failure. Replay
   uses the original plan and evidence. It starts no work on the Host.

## Use a real project

Create a fresh Target. Connect a dedicated Host, declare resources, then
add actions, behaviors and cases or ask a configured Agent to draft them.
A source label alone never grants access to a directory. Each Host belongs
to one Target at a time. A Target can use multiple Hosts.

- [Define actions, cases and Campaigns](definitions.md)
- [Configure an operator, Host bindings and project access](../backend/server/README.md)
- [Connect local Agents and steer testing](agents.md)
- [Review capacity and current limits](scale.md)

The [web](../clients/web/README.md), [terminal](../clients/tui/README.md)
and [desktop](../clients/desktop/README.md) clients share the same server.
With the token file exported above, launch either native client in its own terminal.

```bash
cargo run --locked -p airstrike-tui
```

```bash
cargo run --locked -p airstrike-desktop
```

## Stop, restart and update

Press **Ctrl+C** in the server terminal. The database stays available until
you stop it. For an optional offline check after the first run, use
`scripts/local.sh verify`. It starts the existing private database if
necessary, reconstructs Run history and checks the evidence. The API,
workers and providers stay offline. To stop the database and restart the
application later, use these commands.

```bash
scripts/local.sh stop-db
scripts/local.sh serve
```

`serve` starts the private database and the existing build. After a source
update, stop the server and run `scripts/local.sh` again to rebuild and apply
migrations. `scripts/local.sh setup` performs that preparation without starting
the HTTP server. [Back up the database, configuration and evidence
together](backup.md) before upgrading.

For an existing PostgreSQL installation or a separate static web host, follow
the [database guide](../backend/db/README.md) and
[server guide](../backend/server/README.md). Keep private configuration,
tokens, provider accounts and evidence outside the web directory.
