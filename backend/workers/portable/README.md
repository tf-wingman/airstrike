# Portable command worker

Use [airstrike-worker.py](airstrike-worker.py) on a dedicated Unix Host
with Python 3.9 or later and a small set of trusted fixture commands.
One executable uses the standard library to handle the same SSH probe,
invocation and receipt requests as the [Rust worker](../SSH.md).

The portable worker runs only fixed, locally registered executables. It
offers no sandbox. Each fixture has the worker account's permissions and
must isolate its own effects and clean up external resources. Use the Rust
worker for scripts, browser or HTTP requests, Echo steps and transfer of
build or fixture files.

## Install

1. Follow the [SSH setup](../SSH.md) for a dedicated unprivileged account,
   Target UUID, pinned host key and restricted SSH command. Keep all files
   under operator control, outside the project under test.
2. Copy the worker to an absolute executable path on the Host. Set the first
   line to the absolute system Python path followed by `-IS`, for example
   `#!/usr/local/bin/python3 -IS`. This disables user site packages,
   interpreter environment overrides and Python startup hooks.
3. Give the worker account an owner-only persistent directory and a mode
   `0600` JSON profile. Replace the identifiers and paths below.

```json
{
  "target_id": "95fa56fa-a01e-4c45-a481-213201f4038e",
  "data_dir": "/var/lib/airstrike/worker",
  "profile": {
    "identity": "fixture-host-01",
    "max_timeout_ms": 120000,
    "commands": {
      "verify": {
        "trusted": true,
        "executable": "/opt/fixtures/verify",
        "args": ["--smoke"],
        "cancel_grace_ms": 1200
      }
    }
  }
}
```

The profile can include `label`, `platform`, `architecture` and `redact`.
A declared platform or architecture must match the Host. Each command may
set a fixed `env` dictionary. Each invocation starts in a fresh private
working directory with empty stdin, a system PATH, a UTF-8 locale and private
HOME and TMPDIR. Only the operator can override this environment.

Run a probe on the Host. Check the returned identity and command names.

```sh
printf '%s\n' '{"kind":"probe"}' | /opt/airstrike/airstrike-worker.py --config /etc/airstrike/worker.json serve
```

In the [server binding](../SSH.md#bind-the-host-on-the-server), set
`worker_path` and `config_path` under `[workers.profile.ssh]` to those remote
paths. Set `commands = { verify = {} }` under `[workers.profile]` and grant
the same timeout. Probe from the server before scheduling a step with
`{"kind":"command","command":"verify"}`. The client supplies only the
registered command key.

## Evidence and recovery

Emit concise UTF-8 text, one observation per line. Each output stream has a
64 KiB limit. The worker masks configured environment values, profile
`redact` literals and common credential patterns before streaming or saving
evidence. Keep credentials out of fixture arguments and output.

The worker saves a dispatch claim before launching a command and a receipt
after cleanup. Keep the private data directory across upgrades. Duplicate
requests recover the recorded outcome. An incomplete or unverifiable claim
leaves the effect uncertain. Reconcile external resources before retrying.

On a timeout, detected disconnect, invalid UTF-8 or output overflow, the
worker requests termination of the command's process group, waits up to
`cancel_grace_ms` (default 1200, maximum 300000), then stops remaining group
members. After an output failure it drains both pipes, discards further
output and marks the outcome uncertain. Detached processes and
external resources are the fixture's responsibility. A long cleanup can
outlive the SSH connection. Look up the receipt using the original request.

## Verify locally

From the repository root, run tests with disposable local files and pipes.
The optional Rust executable enables bidirectional receipt compatibility
tests. No SSH account or network access is needed for the tests.

```sh
python3 -IS backend/workers/portable/test_worker.py
cargo build --locked -p airstrike-workers --bin airstrike-worker
AIRSTRIKE_RUST_WORKER="${CARGO_TARGET_DIR:-target}/debug/airstrike-worker" python3 -IS backend/workers/portable/test_worker.py
```
