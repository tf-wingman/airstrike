# Dedicated SSH workers

An AirStrike server can dispatch a step to a remote Host over OpenSSH. The
operator installs the worker, dedicates the Host to one Target and keeps the
SSH credentials and worker profile outside both repositories. The client
selects a binding by name. A case cannot change its SSH destination, account,
command line or profile.

## Install the remote worker

Choose the worker for the tasks you plan to run.

- Use the Rust worker below for sandboxed commands, scripts, Echo, HTTP,
  browser journeys or file transfer between phases.
- On Unix with Python 3.9 or later, use the [portable command worker](portable/README.md)
  for fixed, trusted fixtures that provide their own isolation. Follow its
  installation and probe instructions, then [restrict SSH access](#restrict-ssh-access)
  using the executable and configuration paths you chose.

When switching workers, finish active work first. Preserve the Target ID,
Host identity and private journal so a duplicate delivery can recover its
receipt. Review the profile for the new worker. Only the portable worker
accepts `cancel_grace_ms` on a command.

### Install the Rust worker

Build the worker for the Host's OS and architecture from the same release as
the server. Run this command from the AirStrike repository root.

```sh
cargo build --locked --release -p airstrike-workers --bin airstrike-worker
```

Install the resulting `airstrike-worker` executable in a directory controlled
by the operator, such as `/usr/local/bin`. Give it a dedicated unprivileged OS
account. Create a private persistent data directory outside all checkouts.
Keep it through upgrades and restarts so the worker can identify duplicate
deliveries and return existing receipts.

Write a JSON file on the remote Host. Replace the sample Target UUID with the
actual AirStrike Target ID. Use the same stable identity for every alias of
this Host or VM. Assign a separate identity to each distinct Host or VM.

```json
{
  "target_id": "95fa56fa-a01e-4c45-a481-213201f4038e",
  "data_dir": "/var/lib/airstrike/worker",
  "profile": {
    "identity": "fixture-host-01",
    "max_timeout_ms": 120000
  }
}
```

The default file is `/etc/airstrike/worker.json`. An operator can override
it with `AIRSTRIKE_WORKER_CONFIG` or `--config`. Use a regular file up to
1 MiB owned by the worker account with mode `0600`. On Unix the worker
rejects symlinks, files owned by another user and files with permissions
for the group or others.
The data directory path must be absolute. The remote profile must be local
and omit `ssh`. This example supports an Echo step without any additional
task permissions.

Check the local installation as the worker account. A successful probe
returns one JSON line containing the Host identity and capabilities.

```sh
printf '%s\n' '{"kind":"probe"}' | /usr/local/bin/airstrike-worker serve
```

## Restrict SSH access

Provision a dedicated authentication key. Keep its private half on the
AirStrike server. Restrict its public half to the worker command on the
remote Host. For OpenSSH, an example `authorized_keys` entry follows.
Replace the placeholder with the actual public key material.

```text
restrict,command="/usr/local/bin/airstrike-worker --config /etc/airstrike/worker.json serve" ssh-ed25519 PUBLIC_KEY_MATERIAL
```

Keep account startup scripts silent on stdout. Reserve this account and
its configuration, binaries and journal for the worker. Grant direct
execution only to independently isolated, operator-approved fixtures.

## Bind the Host on the server

Add a worker entry to the server's operator TOML file. Replace the sample
Target UUID with the same ID used on the remote Host. Use a unique binding
key. This example uses an SSH account named `runner`. The port defaults to 22.

```toml
[[workers]]
key = "fixture-ssh"
target_id = "95fa56fa-a01e-4c45-a481-213201f4038e"

[workers.profile]
identity = "fixture-host-01"
label = "Linux fixture"
platform = "linux"
architecture = "x86_64"

[workers.profile.ssh]
host = "worker.example.org"
port = 22
user = "runner"
identity_file = "/etc/airstrike/keys/fixture-01"
known_hosts = "/etc/airstrike/pins/fixture-01"
# Optional absolute paths on the remote Host
worker_path = "/usr/local/bin/airstrike-worker"
config_path = "/etc/airstrike/worker.json"
```

- Use a DNS name or IP address. The server runs `/usr/bin/ssh` without
  user or system SSH configuration, agent access, forwarding or a terminal.
  Authentication must succeed with the specified key in batch mode.
- Verify the Host public key through a trusted provisioning channel. Pin that
  key to the exact host in a dedicated OpenSSH known-hosts file. For a
  nonstandard port use `[worker.example.org]:2222` as the host field.
  AirStrike refuses unknown or changed keys and never updates this file.
- Keep `identity_file` and `known_hosts` on the server. Protect the key with
  mode `0600`. Keep the pin file and parent directories under operator control.
- Set `worker_path` if the remote executable is outside the login account's
  PATH. Set `config_path` to pass a remote file to `--config`. Omitting both
  requests `airstrike-worker serve`. An SSH forced command takes precedence,
  so keep its paths consistent with the binding.
- Use absolute paths with ASCII letters, digits, slashes, dots, underscores
  and hyphens. Remote paths must name files without empty, `.` or `..`
  components. Only the operator can change these settings.
- Restart the server, select the `fixture-ssh` binding for the Target's
  SSH Host and probe it before scheduling work.
  A successful probe checks the reported identity and configured platform
  and architecture. Every invocation also checks the Target UUID at the
  remote worker.
- Grant task capabilities in both profiles. For a named command, declare
  its name on the server, for example `commands = { verify = {} }` under
  `[workers.profile]`. Set its absolute executable and fixed arguments on
  the remote Host. Configure
  [HTTP](HTTP.md) and [browser](browser/README.md) grants explicitly.
  Keep sensitive configuration on the machine where it is needed.

## Transfer build and fixture files

Use the [file grants](README.md#pass-build-and-fixture-data-between-commands)
when a command needs a previous phase's output from this attempt. Set
`publish = true` on each producer in the server profile and `"publish": true`
in its remote command configuration. Declare the same ordered list of
`inputs` on both ends for each consumer. The server fetches verified files,
and the remote worker checks its own grants before staging read-only copies.
The SSH command line stays fixed. Use nonsecret files because published
outputs are visible as binary run evidence.

## Delivery and recovery

Each SSH connection requests the worker command fixed by the binding. The
server sends one JSON line on stdin, then closes stdin. The worker checks
EOF before dispatch. Requests, input files and configuration use named JSON
objects with unique decoded keys.

Ordinary requests and all request metadata are limited to 1 MiB excluding
the newline. Only the base64 data for `build.bin` and `fixture.bin` receives
additional space. Each file must contain 1 byte through 8 MiB before
encoding. The complete request must fit within 24 MiB. These limits also
apply to read-only receipt lookups, which must carry identical input bytes.

A probe returns a capability record. An invocation may emit live logs
followed by one outcome. Live logs are best effort with a bounded channel
and a 4 MiB budget. A step may return one phase file or screenshot of up
to 8 MiB. The full JSON response has a 40 MiB framing limit, including
the encoded attachment. The server requires one complete terminal record,
clean EOF and a successful SSH exit.

An interrupted SSH session leaves ownership uncertain. The remote worker
requests cancellation on Unix hangup, termination, interrupt or a detected
closed output pipe. Disconnection alone cannot prove the remote effect
stopped. Keep the Host reserved until the original work is reconciled.
The read-only `receipt` request uses the same identity and complete invocation
as the original `invoke`. It can recover a durable outcome without launching
the step again. A missing or unverifiable receipt leaves the Host uncertain.
If the Host key changes, verify the new identity through the provisioning
channel before replacing the pin.

Run the transport and forced-command tests without any SSH account or
network connection.

```sh
cargo test -p airstrike-workers --lib ssh::
cargo test -p airstrike-workers --test serve
```

### Verify against installed OpenSSH on Linux

Run this opt-in test from the repository root as an unprivileged user.
It requires enabled user namespaces, bubblewrap, `ssh`, `ssh-keygen` and
`/usr/sbin/sshd` on a merged `/usr` system.

```sh
cargo test --locked -p airstrike-workers --test installed -- --ignored --nocapture
```

Bubblewrap creates a private network with only loopback and disposable
account files, home, configuration and keys. The test starts its own
unprivileged daemon inside that namespace. It rejects a wrong host pin,
probes the forced worker, runs Echo and reads its redacted receipt over
a fresh connection with an empty coordinator journal. The host SSH
service and account configuration stay outside the fixture.
