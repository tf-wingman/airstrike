# AirStrike workers

A worker executes one Step on a dedicated Host. The server chooses the Host,
checks the Target grant and owns scheduling, retries and scoring. A worker
returns observations, including product refusals, and records each delivery
before starting it. A Target definition can request a capability by name.
Only the operator can grant it.

## Configure a local Host

The initial `local` worker supports an Echo task. Use it to check the path
from launch to evidence before granting access to a service or executable.

```json
{"kind":"echo","text":"ready","delay_ms":50}
```

For an existing Target, replace the corresponding worker entry in the server's
private operator TOML. Substitute the Target UUID and fixture paths. Use one
stable Host identity across all aliases. Dedicate each Host or VM to a single
Target. A Target can have several Hosts. Keep the operator file, runtime
directories, credentials and private fixtures outside the repository.

```toml
[[workers]]
key = "local"
target_id = "95fa56fa-a01e-4c45-a481-213201f4038e"

[workers.profile]
identity = "local"
label = "Local fixture"
max_timeout_ms = 120000
allowed_origins = ["http://127.0.0.1:8080"]
allow_scripts = false

[workers.profile.commands.verify]
executable = "/usr/bin/printf"
args = ["%s", "ready"]
```

Restart the server, select the binding in the Target's Host inventory, then
probe it. The public binding lists the available capability names, origins,
transport and platform. The probe checks runtime availability and reports the
Host identity to the server. It does not execute a product command. The
operator controls the runtime and must keep enrolled paths and parent
directories protected against changes by tests and Target authors.

To exercise the named command, set a Step's task to the following JSON and
check that `exit_code` equals `0` and `stdout` equals `ready`.

```json
{"kind":"command","command":"verify"}
```

## Choose the narrowest capability

| Step kind | Grant and execution |
| --- | --- |
| `echo` | Built in. Emits the supplied text after an optional delay. |
| `command` | An entry in `commands` supplies the absolute executable, fixed argument vector and optional `env` dictionary. No case-provided arguments or shell interpolation. The default runs under Linux bubblewrap. |
| `script` | Requires `allow_scripts = true` and Linux bubblewrap. The worker passes the script on stdin to `/bin/sh -s` in a disposable namespace. |
| `http` | Requires an exact entry in `allowed_origins`. Each origin grants all supported methods and paths. See [HTTP steps](HTTP.md). |
| `browser` | Requires both the browser adapter and `allowed_origins` for the app, assets and APIs. See [browser journeys](browser/README.md). |
| `agent` | The server's agent driver handles these separately. A deterministic worker refuses them. |

For a remote Host, [pin the SSH Host key and bind the worker](SSH.md).
The Rust worker handles the deterministic Step kinds above. On Unix with
Python 3.9 or later, the [portable worker](portable/README.md) can run
fixed, trusted commands with the worker account's permissions. It has no
sandbox. Both ends enforce their profiles. Keep the remote worker's
private journal across upgrades.

### Commands and scripts

The default process sandbox requires Linux, enabled user namespaces,
`/usr/bin/bwrap` with `--disable-userns` and `--json-status-fd` support,
and the usual merged `/usr` binaries and libraries. It mounts system binaries
and libraries read-only, allocates private writable `/tmp` and `/work`, and
isolates the network, processes and other namespaces. The checkout, operator
configuration and journal are outside the namespace. Each Step starts fresh.
A script cannot access state from an earlier Step. An executable with private
library dependencies may require a packaged fixture.

To check the namespace, set `allow_scripts = true` in the profile and restart
the server. Run this script, then remove the grant if it is no longer needed.

```json
{"kind":"script","script":"test -w /work && test ! -w /usr/bin && echo ready"}
```

The sandbox limits files to 32 MiB, private temporary filesystems to 32 MiB
each, shared memory to 16 MiB and each process's address space to 512 MiB.
It caps per-process CPU time at the Step deadline rounded up to seconds and
sets a per-account process limit with headroom for 64 tasks, subject to lower
inherited limits. Run a dedicated unprivileged account under a cgroup or
equivalent Host policy for aggregate CPU, memory and process limits. Use a
separate VM where the threat model requires a kernel boundary.

Set `trusted = true` on a particular named command only for an independently
isolated fixture maintained by the operator. This bypasses bubblewrap and
its resource limits. The fixture runs as the worker account with its host
permissions and network access. A fixed executable can still interpret files,
load plugins or launch other commands. Keep such code and dependencies under
operator control. The fixture must manage its own external effects, rollback
and any descendants that detach from its process group. Use a dedicated
scratch checkout when testing a build. Never grant a shell that evaluates
Target-controlled input on the Host.

Trusted commands start in a fresh private directory with a clean environment,
a fixed system path, locale and private `HOME` and `TMPDIR`. Explicitly set
needed environment variables in the command's `env` dictionary. Avoid secrets
in command-line arguments. Preserve the worker's process group so cancellation
can stop descendants. Process execution requires a Unix worker.

### Pass build and fixture data between commands

By default each command starts with no files and publishes none. To move
data across workspaces or Hosts, enroll the producer and consumer commands
explicitly. Only fixed commands participate. The server selects the verified
artifacts from this attempt and checks their stored bytes again before use.

| Phase | Allowed `inputs` | Output when `publish = true` |
| --- | --- | --- |
| Build | None | `build.bin` |
| Fixture | Optional `build.bin` | `fixture.bin` |
| Case command | Either or both, once each | Publication forbidden |

For a local example, add these grants to the worker above. Sandboxed file
handoff requires bubblewrap with `--ro-bind-fd` and `--bind-fd`. Each mount
exposes one pinned file. The worker never shares a workspace directory.

```toml
[workers.profile.commands.make_sample]
executable = "/usr/bin/sh"
args = ["-ec", "printf sample > output.bin"]
publish = true

[workers.profile.commands.stage_sample]
executable = "/usr/bin/cp"
args = ["--", "build.bin", "output.bin"]
inputs = ["build.bin"]
publish = true

[workers.profile.commands.compare_sample]
executable = "/usr/bin/cmp"
args = ["--", "build.bin", "fixture.bin"]
inputs = ["build.bin", "fixture.bin"]
```

Set the Case’s `build` to `make_sample` and `fixture` to `stage_sample`.
Run a Step with `{"kind":"command","command":"compare_sample"}` and expect
exit code `0`. For separate Hosts, grant each command on the Host that runs
it. Keep `inputs` in exactly the same order on both ends of an SSH binding.
Set `publish` on both ends for a producer. Missing inputs block the consumer.

The worker writes read-only input copies into the working directory and
precreates an empty `output.bin` for publishers. Write to it in place.
On exit code `0` the worker collects the original regular file, checks
that it has a single link and accepts 1 byte through 8 MiB. Removing or
replacing it, including by atomic rename, fails collection. A nonzero exit
publishes nothing. The worker removes the private workspace after each Step.

**Use nonsecret data only.** Each output is an `application/octet-stream`
artifact available to users who can view the run’s binary evidence. A match
for an installed redaction literal or command environment value withholds
the whole file. Encoded or unknown secrets may escape detection. AirStrike
never unpacks or executes the bytes. Consumers should treat inputs as
untrusted data and keep them out of shell expressions and credential stores.

### Browser journeys

Add the following section to the same worker entry. Replace the sample paths
with absolute paths from the installation. Stage only approved upload files in
a private directory and omit `upload_dir` when uploads are unnecessary.

```toml
[workers.profile.browser]
node = "/opt/node/bin/node"
executable = "/opt/airstrike/backend/workers/browser/bin/airstrike-browser.mjs"
chromium = "/usr/bin/chromium"
upload_dir = "/var/lib/airstrike/fixtures/uploads"
```

Check the approved fixture's home page and capture the viewport.

```json
{
  "kind":"browser",
  "url":"http://127.0.0.1:8080/",
  "steps":[{"op":"visible","selector":"h1"}],
  "screenshot":true
}
```

The worker verifies the adapter's exit status, step order, operation names
and IDs, then accepts a regular PNG attachment up to 8 MiB from the fresh
workspace. A failed browser assertion has exit code 1 and remains available
for scoring. A missing runtime or denied action cannot satisfy a product
assertion. Browser DNS and network policy belong on the Host. HTTP requests
use an independent resolver and client.

For fills populated from prior Steps, the server marks the resolved value
with `data_only = true`. Both the server and the executing Host screen that
value for credentials, configured redaction literals and redaction markers
before any browser action. The browser also checks the destination field.
For SSH, include literals needed for pre-dispatch screening in the server's
worker profile.

## Evidence and recovery

- The default Step timeout is 30 seconds. Its profile ceiling defaults to
  120 seconds and can be configured up to one day. Cancellation requests a
  graceful process exit before forcefully stopping remaining group members.
  The supervisor keeps the child waitable until after its last signal.
- Request metadata is bounded at 1 MiB, including framing fields. Up to two
  phase inputs have a separate allowance within a 24 MiB SSH envelope. Echo
  text, scripts, HTTP bodies and each process output stream have a 64 KiB
  limit. Invalid or excessive output produces an error. A full live log
  queue can drop frames. The receipt marks gaps with `Live log incomplete`
  and retains the observations.
- The worker masks configured `redact` literals, the selected command's
  environment values and common credential patterns before storing text
  evidence. Each JSON Lines record is decoded and masked on either stream.
  Repeated object keys or keys that collide after masking invalidate the
  observation. The worker withholds the ambiguous record before scoring.
  Matchers see the masked text. Pattern matching cannot guarantee
  secret removal. Keep secrets out of test inputs, prompts and outputs.
  Treat screenshots, logs and receipts as sensitive Target data.
- The private Host journal binds the Target, attempt ID and Step key to a
  payload digest. Repeating the same delivery retrieves the recorded result
  or reports uncertain ownership. A changed payload is rejected. A fresh
  authorized retry needs a new attempt ID. Keep the same durable, private
  journal root across restarts and aliases. Do not remove it to retry work.
- A read-only receipt lookup never starts a Step. Loss of a reply, uncertain
  external writes or failed cleanup require reconciliation before reassignment.
  Check the actual service state and worker account before releasing the Host.
  Process termination cannot undo external effects.

## Verify the worker

The default suite covers loopback HTTP, durable delivery, subprocess cleanup,
phase handoff, the SSH protocol and the worker CLI. The namespace tests run
when bubblewrap is installed. Build and run from the repository root.

```sh
cargo test --locked -p airstrike-workers
cargo clippy --locked -p airstrike-workers --all-targets --no-deps -- -D warnings
```

After installing the [browser prerequisites](browser/README.md), run the
optional integration test. It opens a disposable loopback page, checks the
result of a click, captures a PNG and verifies receipt recovery.

```sh
AIRSTRIKE_TEST_NODE="$(command -v node)" cargo test --locked -p airstrike-workers --test browser -- --ignored
```
