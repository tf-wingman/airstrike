# Linux runner isolation

Local and [remote workers](../remote/) use this crate for collection and execution. The executor authorizes each selection and owns its resources. Each call runs one native command in a fresh Bubblewrap sandbox. If isolation fails, the worker cannot run that command.

## Prepare a worker

Use an unprivileged account on a Linux host with private temporary storage. Enable user namespaces and unprivileged OverlayFS mounts. Install `/usr/bin/bwrap` with `--disable-userns` and `--tmp-overlay`, and `/usr/bin/prlimit`. A [private remote worker](../remote/README.md) can use its own Bubblewrap binary. This worker expects system tools in `/usr/bin` and libraries in `/usr/lib`.

Install only the runners for that host. These examples assume a new worker tools directory.

```sh
tools="$HOME/.local/share/airstrike/tools"
uv venv --python /usr/bin/python3 "$tools"
uv pip install --python "$tools/bin/python3" pytest
npm install --prefix "$tools" @playwright/test
```

- **pytest** uses the worker environment above. Use a system interpreter such as `/usr/bin/python3.14` when `python3` is a version selector. Install required plugins there and enable them explicitly. Automatic plugin loading is off.
- **Cargo** uses the stable Rustup toolchain for the host architecture on GNU/Linux. The worker mounts its `bin` and `lib` directories. Builds run offline. For public dependencies, provision regular files in `$tools/cargo/registry/{index,cache}/index.crates.io-<16 hex digits>`. Use a separate copy of the public sparse index and matching crate archives. Exclude credentials, links, private registries, local configuration and source caches. Cargo unpacks archives into private temporary storage.
- **Playwright Test** uses `$tools/node_modules`. Node comes from the active nvm installation under `$HOME/.nvm/versions/node` if `NVM_BIN` is set. Otherwise use the system Node executable. On hosts with system Chromium, select it in the test using `test.use({launchOptions: {executablePath: '/usr/bin/chromium'}})`. The worker cannot read a user's browser profile or browser cache.

The worker can also use `/usr/bin/pytest`, `/usr/bin/cargo` and `/usr/bin/playwright` if the corresponding user installation is absent.

## What a test can use

| Path | Access |
| --- | --- |
| `/work` | Private writable overlay on the frozen test snapshot. Changes disappear after the command. |
| `AIRSTRIKE_SOURCE` | Optional read-only source snapshot at `/source`. |
| `AIRSTRIKE_PRODUCT` | Optional read-only package snapshot at `/product`. Supply regular files and directories without hidden entries or links. |
| `AIRSTRIKE_RESOURCE` | An authorized local resource at `/resource/<id>` can persist between commands. The executor creates and releases each private directory. |
| `AIRSTRIKE_OUTPUT` | Write the requested evidence files under `/output`. The worker reads only the requested regular files. |

The child sees private loopback, a fresh home and a restricted environment. Use non-secret `TEST_*` values only. Keep credentials out of snapshots and test data. Output filtering can mask known literals and common credential patterns. It cannot recognize every secret.

The worker exposes the system library index at `/etc/ld.so.cache` read-only when it is a regular, root-owned, publicly readable file without group or public write access. The index can list other library paths. The loader can open only files inside the sandbox.

Each invocation gets one synthetic account and group named `runner`, both with ID 1000. The home directory is `/tmp/home`. Read-only account files let the product resolve its own user and group. The host account files stay outside the sandbox.

## Optional browser evidence

Set `TEST_CAPTURE_SCREENSHOTS` to `"1"` in a Playwright profile only when the page is safe to record. Use synthetic data. The worker strips PNG metadata but cannot remove sensitive text from pixels.

For execution the adapter reserves up to six `screenshot-<row>-<attempt>.png` names. Both numbers start at one. The sandbox reads only those names in `/output`. The executor keeps images for matching failed attempts in the Git-ignored run directory. Links, malformed images and oversized files are unavailable.

Use still 8-bit RGB or RGBA PNGs with at most 4,096 pixels per side and 8,847,360 pixels in total. Both the source image and its sanitized base64 payload must fit the smaller of 4 MiB and the configured per-file limit.

## Limits and interruption

- The worker drains standard output and error. It caps each captured stream and file separately and reports truncation. The local cap is configurable up to 64 MiB per item.
- Each command has a 512 MiB temporary filesystem at `/tmp`. The process limit for one file is 512 MiB. Each process has 1,024 file descriptors and core dumps disabled. Use host quotas for total scratch space, memory and process counts.
- Stop or loss of the controller cancels the command. A deadline also stops the process tree. The private PID namespace contains detached children. The worker returns partial evidence, process status and cleanup errors separately.
- The sandbox cannot exercise host devices, privileged operations or remote services. Record those as missing capabilities on this target.

## Verify the installation

```sh
cargo test -p airstrike-sandbox -- --include-ignored
```

The full check needs all three runners, a cached public `anyhow` 1.x crate and system Chromium. It exercises native compilation, private loopback, browser rendering, deadlines, cancellation and evidence handling.

Verified on Bubblewrap 0.13.1, util-linux 2.42.4, Python 3.14.10, pytest 9.2.0, Cargo 1.99.1, Node 26.13.0, Playwright Test 1.66.1 and Chromium 159.
