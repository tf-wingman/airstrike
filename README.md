# AirStrike

Open **Test cases** and expand a case to see its hosts, resources, operations and expected outcomes. Choose **Run tests** to review the host and resource combinations. The target menu controls which resources are available on each host. **Test runs** shows the last 30 runs. Expand a result for its evidence and the case as defined at launch. **Testing methods** controls which cases are eligible for future runs.

## Start

Use Rust stable, Node.js LTS, PostgreSQL 18 and Python 3.11 or newer on Linux. The server listens on http://127.0.0.1:8484 by default. To also listen on a trusted LAN, set `AIRSTRIKE_LAN_IP` to this machine's private IPv4 address before starting the server. Anyone who can reach port 8484 can view results, run tests and use the assistant without signing in.

Create a local database named `airstrike` owned by `dbo` once. Supply the localhost password through `~/.pgpass` or `PGPASSWORD`. From the repository root, run

```sh
npm ci --prefix frontend
npm run build --prefix frontend
cargo run --locked
```

The Rust server migrates the database and serves the built React app. Rebuild the frontend after changing it. A signed-in local `codex` CLI enables the optional assistant. Sending a question shares the conversation, inventory and up to three recent run summaries with Codex. Choosing **Ask about this result** also attaches that result’s evidence to your questions until you remove it.

## Design and review a case

Choose **Add cases → Design with assistant** and describe a rule. For example, ask it to check that passphrase lengths 8, 16 and 32 produce exactly the requested number of characters. Review the proposed operations, expectations and resources. Saving opens the run planner. Execution starts only after confirmation.

The assistant writes bounded checks using a registered tool, up to 12 inputs and up to 24 comparisons. Developers own tool implementations, method definitions and built-in cases. **Revise with assistant** creates a new version of an assistant-authored case. Approved versions persist in PostgreSQL. Drafts are held in memory until approval, eviction or restart.

A failed or blocked check leaves independent checks running. Use **Review result** to record the suspected cause and decision. Acceptance applies only to that individual failure. It preserves the failed verdict and has no effect on future runs.

## Lurker

The default target uses the sibling checkout `../lurker`. Set `AIRSTRIKE_SOURCE` to an absolute checkout path to override it. Local cases run exact Rust tests with Cargo's frozen dependency resolution. Prepare the checkout's toolchain, dependency cache and native build prerequisites first.

SSH cases read `hosts.<host>.ssh` from the checkout's private `tools/lurker-test-suites/conf/site.toml`. The Fedora, openSUSE and NetBSD hosts need a known SSH host key, noninteractive login, Python 3.11+ and a working `lurker` on PATH. Missing prerequisites block individual checks. Local vault safeguards use isolated fixtures. Live file tests use temporary directories.

**Vault lifecycle** runs the reviewed standalone file-vault tool from `../lurker-test-suites/runner/vault_smoke.py` beside the Lurker checkout. The adapter checks its content against the version from commit `31e9782` before sending it to a test host. Each assignment needs at least 640 MiB free in `/var/tmp`, an unprivileged SSH login and the installed Lurker privilege broker or passwordless Lurker command on NetBSD. It creates a new 512 MiB file, mounts it, writes and syncs 8 KiB, reads it, closes, reopens, verifies the bytes, closes and checks cleanup. Linux verifies the requested LUKS2 filesystem on both mounts. NetBSD uses CGD with the native filesystem choice and verifies persistence without identifying the filesystem driver.

If cleanup is unconfirmed, disable the affected host resources and inspect the test session before retrying. The runner refuses a new lifecycle while a previous `as-vault-*` fixture remains.

## Development

The method inventory lives in `backend/src/catalog.rs`. A trusted target directory supplies `target.json` and `runner.py`. Set `AIRSTRIKE_TARGET` to select that directory at startup. The server executes its Python code with the local user's permissions. Review target changes before loading them.

```sh
cargo test --locked
python3 -B -m unittest discover -s targets/lurker
npm run build --prefix frontend
```
