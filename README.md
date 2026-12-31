# AirStrike

Open **Test cases**, select cases, choose **Run tests**, then confirm the hosts. **Test runs** shows the last 30 runs. Expand a result for its evidence and the case as defined at launch. **Testing methods** controls which cases are eligible for future runs.

## Start

Use Rust stable, Node.js LTS, PostgreSQL 18 and Python 3.11 or newer on Linux. The server listens on http://127.0.0.1:8484 by default. To also listen on a trusted LAN, set `AIRSTRIKE_LAN_IP` to this machine's private IPv4 address before starting the server. Anyone who can reach port 8484 can view results, run tests and use the assistant without signing in.

Create a local database named `airstrike` owned by `dbo` once. Supply the localhost password through `~/.pgpass` or `PGPASSWORD`. From the repository root, run

```sh
npm ci --prefix frontend
npm run build --prefix frontend
cargo run --locked
```

The Rust server migrates the database and serves the built React app. Rebuild the frontend after changing it. A signed-in local `codex` CLI enables the optional assistant. Sending a question shares the conversation, inventory and up to three recent run summaries with Codex. Suggestions require review before they can change settings or start a run.

## Lurker

The default target uses the sibling checkout `../lurker`. Set `AIRSTRIKE_SOURCE` to an absolute checkout path to override it. Local cases run exact Rust tests with Cargo's frozen dependency resolution. Prepare the checkout's toolchain, dependency cache and native build prerequisites first.

SSH cases read `hosts.<host>.ssh` from the checkout's private `tools/lurker-test-suites/conf/site.toml`. The Fedora, openSUSE and NetBSD hosts need a known SSH host key, noninteractive login, Python 3.11+ and a working `lurker` on PATH. Missing prerequisites block individual checks. Vault tests use local fixtures. Live file tests use temporary directories.

## Development

The method inventory lives in `backend/src/catalog.rs`. A trusted target directory supplies `target.json` and `runner.py`. Set `AIRSTRIKE_TARGET` to select that directory at startup. The server executes its Python code with the local user's permissions. Review target changes before loading them.

```sh
cargo test --locked
python3 -B -m unittest discover -s targets/lurker
npm run build --prefix frontend
```
