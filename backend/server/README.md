# Operating AirStrike

One Rust server owns an installation. It serves the API, schedules work on
dedicated Hosts and can serve the built web client. Start with the
[local setup](../../docs/start.md) for a first run. Use this guide to grant
capabilities, change the deployment or recover an existing installation.

## Service and private state

Use a dedicated unprivileged Linux account, current stable Rust and
[PostgreSQL 18 or later](../db/README.md). The web build also needs Node.js.
From the repository root, build the server and [CLI](../../clients/rust-sdk/README.md)
with `cargo build --locked --release -p airstrike-server -p airstrike-sdk`.
The commands below assume both binaries are on `PATH`.

| Command | What it does |
| --- | --- |
| `airstrike-server init` | Creates a private TOML file, a separate administrator token and an Echo-only local binding. Add `--web-dir clients/web/dist` to serve a built SPA. Existing credentials are never replaced. |
| `airstrike-server check` | Checks settings, paths and grants without connecting to PostgreSQL, running a test or calling a model. It can create private state directories. |
| `airstrike-server migrate` | Applies embedded migrations using the database owner's `AIRSTRIKE_MIGRATION_URL`. Requires exclusive database ownership while the service is stopped. |
| `airstrike-server verify` | Replays saved Runs and verifies registered evidence with the service stopped. Add `--history` to check every stored revision. |
| `airstrike-server serve` | Connects as the restricted `airstrike_service` login and listens on http://127.0.0.1:8484 by default. |

Pass `--config` or set `AIRSTRIKE_CONFIG` to the private TOML file.

Set the PostgreSQL endpoint at the top of `server.toml`, before any tables.

```toml
database_url = "postgresql://airstrike_service@127.0.0.1:5432/airstrike"
```

Both `serve` and `verify` use this setting. If omitted, they read
`DATABASE_URL`. Keep the database owner login separate and supply it only
to `migrate` through `AIRSTRIKE_MIGRATION_URL`.

Without an explicit configuration path, `init` defaults to
`$XDG_CONFIG_HOME/airstrike/server.toml` and `$XDG_STATE_HOME/airstrike`,
falling back to `$HOME/.config` and `$HOME/.local/state` as the base
directories. Set `--data-dir` during initialization to choose another
state directory.

Keep configuration and state in operator-owned directories with mode
`0700`, outside Git and free of symlinks. Protect the adjacent `token`
file with mode `0600`. Set `AIRSTRIKE_TOKEN_FILE` to its path in the CLI
shell. Keep database credentials out of client environments. A principal
UUID ties a login to its memberships. Keep a configured owner per Target.

## Open a workspace without sign-in

By default, AirStrike requires a token. For a trusted installation, add
`open_access` inside **one existing** `[[principals]]` entry in the private
`server.toml`. Keep its UUID, token digest and Target memberships intact.

```toml
open_access = ["http://127.0.0.1:8484", "http://localhost:8484"]
```

**Anyone who can reach the service can act as this principal.** An operator
can run jobs on its Hosts. An owner can change definitions and memberships.
The audit trail records one shared identity. Limit network access to people
you trust with those permissions. Use individual tokens when attribution matters.

- List the exact origins used to reach AirStrike, without paths or trailing
  slashes. For a LAN deployment, include the public HTTPS origin, such as
  https://airstrike.example.org:8484. HTTP is limited to loopback.
- Serve the web build from the same origin with `web_dir`. Forward the
  original Host including its port through any reverse proxy. AirStrike checks
  the Host, Origin and browser fetch metadata. Network clients can set these
  headers themselves. The separate `origins` setting only configures CORS.
- Run `airstrike-server check`, restart AirStrike, then reload the page.
  With both token variables unset, `airstrike me` should show the shared user.
  Sending explicit credentials still selects that identity or fails if invalid.
- To require sign-in again, remove `open_access` and restart the service.

## Give a reviewer access

Run `airstrike-server issue-token "Review team"` with the same private
configuration. The command writes a new token beside the configuration
and prints a `[[principals]]` entry with a UUID and digest. Only the file
contains the login secret. Review and append the entry to the configuration,
run `airstrike-server check`, then restart. The new login has no Targets yet.

As a Target owner, run `airstrike member TARGET_UUID PRINCIPAL_UUID viewer`
for each permitted Target. Use `operator` for someone who can launch tests.
Share the private token through a secure channel. A member can verify access
with `airstrike me` and `airstrike targets`. Use `remove` in place of the role
to revoke that membership.

## Grant a command to one Target

1. Create a Target as an administrator. Use `airstrike targets` to find its
   UUID and set the shell variable `target` to that value. This example
   needs the local Host free for enrollment.
2. Append this example to the private TOML, replacing the UUID. It uses
   [Linux bubblewrap](../workers/README.md#commands-and-scripts) and a fixed
   executable and arguments. Leave `trusted` unset to keep the sandbox.

   ```toml
   [[workers]]
   key = "diagnostics"
   target_id = "01925f38-9124-7062-9338-1b14eecf575b"

   [workers.profile]
   identity = "local"
   label = "Local diagnostics"

   [workers.profile.commands.verify]
   executable = "/usr/bin/printf"
   args = ["%s", "ready"]
   ```

3. Run `airstrike-server check`, let active work finish and restart. Confirm
   `airstrike bindings "$target"` lists `diagnostics` for that UUID.
   As the Target owner, add a test Host with key `runner` and binding
   `diagnostics`. Verify availability with `airstrike probe "$target" runner`.
4. In a [test case](../../docs/definitions.md), use the Step task
   `{"kind":"command","command":"verify"}`. Check that `stdout` equals
   `ready` and `exit_code` equals `0`. The probe alone never runs the command.

The worker `key` selects a profile. Its `identity` identifies the actual
Host or VM. Use one stable identity across aliases, including SSH aliases.
Omitting `target_id` offers the binding to all Targets. A Host can still
belong to only one Target at a time. Disabling it or archiving the Target
retains the reservation. To transfer a Host, resolve any quarantined jobs
and clear its binding on the active, idle Target first.

| Additional capability | Operator action |
| --- | --- |
| [HTTP](../workers/HTTP.md) | Add exact fixture origins to `workers.profile.allowed_origins`. Each grants all supported methods and paths on that origin. |
| [Chromium](../workers/browser/README.md) | Configure the browser adapter and allow the required site, API and asset origins. |
| [SSH](../workers/SSH.md) | Pin the remote Host key, dedicate a worker account and preserve its private journal across upgrades. |
| [Source discovery](src/discovery/README.md) | Set `source_root` to a sanitized, read-only snapshot. The source label in a client grants no file access. |
| [Codex or OpenCode](../providers/README.md) | Set `codex_binary` or a dedicated loopback `opencode_endpoint` for the Target. Prefer separate credentials. A local provider can forward data to a remote model. |

For source and provider access, append **one** `[[targets]]` table per Target.
If an older file has a top-level `targets = []`, remove it first. Put the Target UUID in
`id` and combine its grants in that table. Keep snapshots separate from
private state. Check and restart after edits, then refresh the model list
in [Agents](../../docs/agents.md). Deterministic cases need no provider.

On Unix, an operator can explicitly [reuse a Codex login](../providers/README.md#reuse-an-existing-codex-login-on-unix)
by adding `codex_login_home` alongside `codex_binary` for a trusted Target.
That Target uses the account's model access and allowance. Its working
directory and conversation history stay separate.

**Automatic investigation** is off by default. To let the Solver inspect a
new quarantine or exhausted infrastructure retry, set `auto_investigate = true`
in that Target's `[[targets]]` table. Configure its provider and enable a Solver
in the client. This grant allows a model to inspect scoped evidence. Ordinary
failed product checks stay on the deterministic path. A Solver proposal does
not itself authorize an external repair. Follow the
[incident recovery guide](../../docs/recovery.md) to inspect a quarantine,
approve a specific action or review a recurring blocker.

## Serve the web client

For same-origin hosting, set top-level `web_dir` to the built `dist`
directory. The server loads the public files at startup. Restart after
rebuilding. For a [separately hosted SPA](../../clients/web/README.md),
omit `web_dir`, put the public HTTPS API origin in the deployed
`airstrike.json` and set the server's top-level
`origins = ["https://console.example.org"]` to the exact client origin.
Use a TLS reverse proxy for remote access. Keep tokens, source snapshots
and private configuration outside the public build.

## Restart and recovery

- For upgrades, let work finish and stop the server with Ctrl+C or
  SIGTERM. Back up PostgreSQL, the private configuration and `data_dir`
  together. Preserve worker receipts, provider state and evidence objects.
  Preserve symbolic links without following them to external login files.
  Run the new binary's `migrate` and `check` commands before `serve`.
  Confirm `curl -fsS http://127.0.0.1:8484/health` and `airstrike me`.
- Follow the [restore drill](../../docs/backup.md) to check a backup in a
  separate installation. With the API stopped, `airstrike-server verify`
  replays recorded decisions and verifies registered files for Targets with
  a configured owner, including archived Targets. Use the restricted service
  login in `DATABASE_URL`. Add `--target UUID` to inspect one Target or
  `--history` to reconstruct every revision. Compare counts to the original
  installation and reconcile open work and quarantines before dispatch.
- The server locks the data directory and holds a PostgreSQL session
  advisory lock. Use a persistent database connection. If another instance
  owns either resource, locate that process before restarting.
- Startup reconciles active Targets with configured operator or owner
  access. An abandoned queued chat turn becomes interrupted. An in-flight
  turn becomes uncertain. Inspect provider and Target history before retrying.
- For uncertain worker effects, inspect the job log, receipt and actual
  service state. Never erase the journal to force another dispatch. Approval
  records a decision. A Target owner must resolve the incident with a note
  explaining how safe release was verified.
