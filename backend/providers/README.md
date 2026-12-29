# Local AI providers

AirStrike runs the client for each AI provider on the backend machine. The
provider can still send the prompt, attached evidence and earlier conversation
to a remote model. Only enable a provider for a Target whose data may go to
that destination. Scripted testing does not require a provider.

## Before connecting a Target

- Prefer a dedicated account or credential per Target. The operator can
  explicitly [reuse a Codex login](#reuse-an-existing-codex-login-on-unix)
  for trusted projects. Give every Target its own private provider state
  and empty work directory outside all source checkouts and Git. Run the
  provider as an unprivileged user with access only to the intended state.
  Use an isolated service or container to constrain filesystem and network
  access. Avoid inherited plugins and shared tool servers.
- On the backend, register a single operator-controlled connection for the
  Target UUID and provider. Keep credentials in server-side secret storage.
  Never accept a binary, state path, server URL or native thread ID from chat,
  a browser or a test case.
- AirStrike uses the model catalog from the chosen provider. The preferred
  Codex selection is `gpt-6.1-sol` with `high` effort. The equivalent OpenCode
  selection requires the account to advertise `openai/gpt-6.1-sol` and the
  native `high` variant. An absent effort means provider default. An unavailable
  choice blocks that Agent's work until the operator restores access or the
  user explicitly selects a supported choice.
- An advertised model can still fail when the provider checks the account's
  entitlement on first use. Discovery makes no inference request.

## Register a provider in the server configuration

Create the Target first and copy its UUID. Edit the operator TOML file the
server reads. Use one `[[targets]]` entry per Target. If the file contains
`targets = []`, remove that empty setting and append the new table at the
end. If a table already exists for this UUID, add the provider fields there
and preserve its other settings.

This example enables both providers. Replace the UUID and absolute paths
with your own. Omit the fields for any provider you do not want to enable.

```toml
[[targets]]
id = "01925f38-9124-7062-9338-1b14eecf575b"
codex_binary = "/usr/bin/codex"
opencode_endpoint = "http://127.0.0.1:48739"
opencode_password_file = "/run/secrets/airstrike/example-target-opencode"
```

Keep the OpenCode password in a private file readable by the server account.
The endpoint must use `127.0.0.1`, a dedicated port and no trailing slash.
After preparing the chosen providers, finish active work and restart the
server to load the grants. Open this Target's Agents screen and refresh the
catalog before assigning a model.

## Codex app-server

Tested with Codex 0.180.0 on Linux. Choose one login method per Target.
In both modes the adapter starts each app-server with a cleared environment
and exchanges JSON over stdio. It disables shell execution, browser access,
search, plugins and common tool features. It requests a read-only sandbox
with no network access for tools and refuses provider approval requests.

### Reuse an existing Codex login on Unix

If the service runs under an account already signed in to Codex, add the
following fields to the authorized Target's `[[targets]]` entry. Use your
actual paths. This example assumes `codex login status` succeeds for the
service user with that file-backed login.

```toml
codex_binary = "/usr/bin/codex"
codex_login_home = "/home/operator/.codex"
```

The login directory must be absolute, free of symlinks, owned by the service
user and private (normally `0700`). Keep it outside AirStrike's data directory,
web assets and Target source roots. Its `auth.json` must be a private regular
file (normally `0600`). AirStrike checks file metadata. Codex handles the
credentials and refreshes them through its usual locks.

The Target has a separate working directory, configuration and history under
`<data_dir>/providers/<target_uuid>/codex-login/<grant_digest>`. The adapter
links only `auth.json`, `auth.lock` and `auth.json.lock` to their exact
operator-authorized locations. It rejects substitutions. User instructions,
tools, plugins, sessions and model preferences stay in the original home.

The Target uses the operator account's model access and allowance. Grant
this only to Targets trusted to use that account. To withdraw the grant,
remove `codex_login_home` and restart the server. This switches to dedicated
state. Remove `codex_binary` too to disconnect Codex. Existing history and
links stay in the inactive grant directory. Avoid dereferencing symlinks
when backing up provider state. Never run a login or logout command from
the linked directory.

### Use a dedicated Codex login

Omit `codex_login_home`. The server derives the provider state
directory from `<data_dir>/providers/<target_uuid>/codex`. Use the absolute
`data_dir` from the server configuration. The default is
`~/.local/state/airstrike` under the service user's home.

Run the following as the account that will launch the provider. Adjust the
first three variables to match the server configuration. This example uses
device login for a headless service.

```sh
(
  set -eu
  umask 077
  DATA_DIR="$HOME/.local/state/airstrike"
  TARGET_ID="01925f38-9124-7062-9338-1b14eecf575b"
  CODEX_BIN="/usr/bin/codex"
  STATE_DIR="$DATA_DIR/providers/$TARGET_ID/codex"
  CODEX_HOME="$STATE_DIR/home/.codex"
  mkdir -p "$CODEX_HOME" "$STATE_DIR/work"
  cd "$STATE_DIR/work"
  env -i HOME="$STATE_DIR/home" CODEX_HOME="$CODEX_HOME" PATH=/usr/local/bin:/usr/bin:/bin \
    "$CODEX_BIN" login --device-auth -c 'cli_auth_credentials_store="file"'
)
```

An interactive machine can omit `--device-auth`. For API key login replace
that flag with `--with-api-key` and pipe the key from a secret manager into
the login command. Keep `auth.json` private. If organization policy forbids
file-backed credentials, leave this connection disabled.

The adapter requires private directories on Unix, normally mode `0700`.
It uses the isolated `home/.codex` for credentials and history and requires
`work` to remain empty. It rejects a local Codex configuration, hooks file,
instruction files or a symlink in place of the credential file or its locks.

### Verify the connection

Run `airstrike-server --config /path/to/server.toml check`, restart the
service and run `airstrike models TARGET_UUID` with your AirStrike login.
“The operator has not connected this provider” means the Target lacks a
provider grant in the running server. A sign-in message means the provider
was configured but cannot authenticate. Model discovery submits no prompt.

Codex authentication and protocol references are available at
https://learn.chatgpt.com/docs/auth and https://learn.chatgpt.com/docs/app-server

## OpenCode server

The adapter uses the experimental OpenCode 2.6 HTTP API, tested with 2.6.7.
Supply a dedicated server for each Target. Use an empty working directory
outside any repository, isolated home and XDG directories and the minimum
provider configuration. Check for inherited system or ancestor configuration.

The following settings can be merged into the isolated
`$HOME/.config/opencode/opencode.json`. Configure the intended model provider
separately.

```json
{
  "share": "disabled",
  "automations": false,
  "snapshots": false,
  "permissions": [
    {"action": "*", "resource": "*", "effect": "deny"}
  ],
  "policies": [
    {"action": "tool.use", "resource": "*", "effect": "deny"},
    {"action": "mcp.use", "resource": "*", "effect": "deny"},
    {"action": "skill.use", "resource": "*", "effect": "deny"},
    {"action": "websearch.use", "resource": "*", "effect": "deny"},
    {"action": "plugin.use", "resource": "*", "effect": "deny"}
  ]
}
```

Set a unique `OPENCODE_SERVER_PASSWORD` through the service's secret manager.
Use the default Basic auth username `opencode`. Launch from the empty work
directory with a unique port per Target.

```sh
opencode serve --hostname 127.0.0.1 --port 48739
```

For this example configure `Connection::OpenCode` with endpoint
http://127.0.0.1:48739 and the same password. A passwordless server exposes
its API to other local processes. Only use one in a private network
namespace. AirStrike accepts literal loopback HTTP origins with a port.
It refuses redirects, proxies, embedded credentials and extra path or query
components. Session creation adds a deny-all permissions rule and a Target
marker. Both are checked again when resuming a session.

The model snapshot may still be populating immediately after startup.
Refresh if the expected provider is missing. API and setup references are
at https://opencode.ai/docs/build/api and https://opencode.ai/docs/config/

## Conversation lifecycle and recovery

The backend must authorize each turn, persist its request and serialize
work on each conversation. Use a fresh thread for an independent trial.
Resume only a stored `Thread` from the same Target and Agent. The binding
includes the native ID and an opaque connection fingerprint. OpenCode
bindings include process identity, so a server restart can require a new
conversation. A provider can conceal credential changes. Rotate the
isolation boundary and start new conversations on any account change.

Keep polling the turn after signalling cancellation. The adapter waits for
a terminal event. An accepted prompt, an interrupt acknowledgement and a
transport disconnect each leave the outcome unresolved on their own.
Record `Error::Uncertain` and reconcile native state before retrying. An
automatic resubmission risks duplicate work.

The adapter returns the final visible assistant text and lifecycle events.
Treat the reply as untrusted data. Keep prompts, raw events, provider state
and authentication material out of logs. AirStrike never grants tool access
in either adapter. Proposed edits and host actions require independent
authorization through the backend. Provider retention policies apply even
after AirStrike archives a conversation.

Run `cargo test -p airstrike-providers` for local simulated protocol tests.
The ignored CLI checks require explicit setup and are excluded from this
command.

On Linux with Bubblewrap, Codex at `/usr/bin/codex` and OpenCode on the
system path, run the compatibility checks against both installed CLIs.

```sh
cargo test -p airstrike-providers --test installed -- --ignored
```

Each test starts its own network namespace with a mock model on loopback,
a fresh home and synthetic credentials. It verifies authentication, model
selection, two turns on one conversation, absence of tools in the model
requests and interruption during a third turn. It needs user namespaces
and the standard Linux layout with shared libraries under `/usr/lib`.
