# Run AirStrike locally

Launch the web client and the Rust server, run two assertions, then inspect
their evidence. The first run uses a local worker with no model, SSH
connection or external service.

## Start from source

Use an existing PostgreSQL 18 or newer server. Follow the
[database guide](../backend/db/README.md) to provision an empty `airstrike`
database, its owner and the restricted `airstrike_service` login. The
examples use TCP on the local PostgreSQL port. AirStrike leaves database
startup and shutdown to the operator.

Build on Linux with Git, stable Rust, a C linker, Node.js LTS, npm and jq.

```bash
git clone https://github.com/tf-wingman/airstrike.git
cd airstrike
npm --prefix clients/web ci --ignore-scripts --no-audit --no-fund
npm --prefix clients/web run build
cargo build --locked -p airstrike-server -p airstrike-sdk --bins
export PATH="$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.target_directory')/debug:$PATH"
```

For a new installation, choose a private absolute path outside Git and the
web directory. The example uses `AIRSTRIKE_HOME` as a shell variable.
Use the same path in both terminals. Skip `init` for existing installations.

```bash
export AIRSTRIKE_HOME="${AIRSTRIKE_HOME:-${XDG_STATE_HOME:-$HOME/.local/state}/airstrike}"
export AIRSTRIKE_CONFIG="$AIRSTRIKE_HOME/config/server.toml"
airstrike-server init --data-dir "$AIRSTRIKE_HOME/state" --web-dir clients/web/dist
```

Add the service connection at the top of `server.toml`, before any tables.
Use the authentication settings required by your PostgreSQL installation.

```toml
database_url = "postgresql://airstrike_service@127.0.0.1:5432/airstrike"
```

Apply the migrations with the database owner's URL. In Bash, the following
prompt keeps the URL out of shell history and limits its use to migration.

```bash
airstrike-server check
(
  read -rsp 'PostgreSQL owner URL: ' AIRSTRIKE_MIGRATION_URL
  echo
  export AIRSTRIKE_MIGRATION_URL
  airstrike-server migrate
)
airstrike-server serve
```

Open http://127.0.0.1:8484. The default setup asks for the token in
`$AIRSTRIKE_HOME/config/token`. To skip sign-in on a trusted installation,
configure [shared access](../backend/server/README.md#open-a-workspace-without-sign-in)
and omit the token export below. Anyone who can reach that service shares
the configured user's permissions. Keep the server running and use a second
terminal for the viewer Campaign.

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
releasing its Host. Use `airstrike targets` to list accessible projects.

1. Open **Document checks** in the browser. From **Overview**, go to
   **Test Design → Spec Matrices**. In **Editing**, the viewer has two
   required operations. The editor's audit requirement still needs a case.
2. Go to **Test Execution → Runs**. Open the viewer job and inspect the
   step logs. A refusal is correct for the viewer. Reopening verifies
   whether the file changed.
3. In **Test Execution → Results**, replay the first run after the simulated
   failure. Replay uses the original plan and evidence. It starts no work
   on the Host.

## Use a real project

Create a fresh Target. In **Test Design → Resources**, connect a dedicated
Host and record its capabilities. A Target can use multiple Hosts. Each Host
belongs to one Target at a time. A source label alone never grants access
to a directory.

In [Spec Matrices](../clients/web/README.md#read-and-edit-a-spec-matrix),
select the configurations and tick required operations or expected behaviors.
In **Test Cases**, link steps to those requirements. Use **Campaigns** to
save groups of tests for repeat runs. To ask for a draft, first configure
a Coordinator in **Automation → Agents**.

- [Define operations, cases and Campaigns](definitions.md)
- [Configure an operator, Host bindings and project access](../backend/server/README.md)
- [Connect local Agents and steer testing](agents.md)
- [Review capacity and current limits](scale.md)

The [web](../clients/web/README.md), [terminal](../clients/tui/README.md)
and [desktop](../clients/desktop/README.md) clients share the same server.
Launch either native client in its own terminal. Both open shared workspaces directly.

```bash
cargo run --locked -p airstrike-tui
```

```bash
cargo run --locked -p airstrike-desktop
```

## Stop, restart and update

Press **Ctrl+C** to stop AirStrike. With `AIRSTRIKE_CONFIG` set to the same
file, run `airstrike-server verify --history` to check saved evidence offline
or `airstrike-server serve` to restart. Both use the configured database.

Before upgrading, [back up the database, configuration and evidence
together](backup.md). Rebuild the binaries and web assets, then repeat the
migration and startup steps. Keep the existing configuration and token.
See the [server guide](../backend/server/README.md) for separate static hosting.
