# AirStrike

AirStrike turns product evidence into a test plan, reviewable cases and executable tests.
The Rust server controls local Codex agents and the test executor. The React workspace
shows the decisions, the evidence for each check and the work that remains.

## Start a local workspace

Use a Linux workstation with stable Rust, Node.js LTS, Git and local PostgreSQL 18
or later. The server uses one operator per instance.

1. Create the `airstrike` database on the existing local PostgreSQL service.
   The server applies the [migrations](backend/db/migrations) on startup.
2. For a new installation, copy [the example](conf/airstrike.example.conf)
   to `conf/airstrike.conf` with mode `0600`. Use TOML syntax. Set the local
   database credentials and an absolute scratch directory outside the checkout.
3. Start your local Codex app-server for the default `proxy` transport.
   AirStrike requests `gpt-6.1-sol` with high reasoning effort. Each assignment
   receives selected evidence. Remove secrets from the authorized inputs.
4. Prepare [local runners](backend/sandbox/README.md) or [remote workers](backend/remote/README.md)
   for the targets that will execute tests. List only installed runners.
   Set `runners = []` for a manual target.
5. Build the frontend and start the server from the repository root.

```sh
npm ci --prefix frontend
npm run build --prefix frontend
cargo run --locked -p airstrike
```

Open http://127.0.0.1:8711/ with the example port. Keep the server running
while an assessment, campaign or schedule is active.

### Share the workspace on a trusted LAN

By default, only the local computer can connect. To keep local access and
listen on one LAN address, set `lan_ip` beside `port` in `conf/airstrike.conf`.
Use the server's private IPv4 address. Restart AirStrike after active work
finishes. For example, `lan_ip = "192.168.2.10"` adds http://192.168.2.10:8711/.
Clients share the operator's permissions over HTTP without a login.
Remove `lan_ip` and restart to restore local access only.

## Test a product

1. In **Products**, add the source checkout or describe the application, service
   or package. Use a separate, clean Git checkout or an empty directory for tests.
   Set the allowed paths, targets and budget. The source snapshot uses committed files.
2. In **Plan**, start an assessment. Review the operations, coverage decisions and gaps.
   **My Profile → Workflow** controls which stages need approval. Existing test
   inspection requires explicit product permission.
3. In **Suites**, review the setup, variants, checks, cleanup and end-to-end
   procedures. The writer reads the same [case records](backend/cases/README.md).
   The Coordinator can edit suite and case descriptions. Only a user can accept
   the exact design for a release.
4. In **Runs**, select the variants, procedures and targets. Start a campaign or
   enable a schedule with a five-field cron expression and time zone. Draft tests
   can run. A native pass alone cannot verify an unobserved check.
5. Open a result to inspect attempts, blocked work, cleanup and missing evidence.
   Reparse saved evidence to apply a parser correction. A retry executes product
   actions again and keeps the earlier attempts.
6. Use **Review release evidence** on a completed run after accepting a design.
   AirStrike checks the original cases, bindings, target build and evidence.
   It shows the new gap count separately. The saved report stays unchanged.
   Only the user can make the release decision.

## Continue an assessment

In **Plan → Workflow**, each progress bar counts processed work items. Agents can
finish in a different order. Check the active count and turns used if the bar
waits for an earlier item.

| Situation | Action |
| --- | --- |
| A worker stopped | Review the inputs. Choose **Retry stage** to continue. |
| A decision lacks an observation method or a time estimate | Choose **Reassess scope**. The selected work can change. |
| Some case descriptions are missing | Choose **Retry missing descriptions**. AirStrike keeps valid cases with unchanged inputs. It can revise invalid generated cases and update procedure links. User edits stay intact. |
| Some executable tests are missing | Choose **Retry missing tests**. AirStrike keeps valid bindings. |
| The instructions need to change | Choose **Request changes** and describe the change. |

A second pass uses the remaining budget and reopens dependent stages. A running
dependent stage must finish or stop first. The two **Retry missing** actions
require gaps and an original stage without revision instructions.

If the server stops, completed agent replies can survive in private scratch
storage. On retry, AirStrike checks each matching reply again. Reuse costs no
new agent turn. Partial replies and steered turns are ineligible. The server
clears these temporary files after delivery or when a new assessment replaces
the workflow. A stage retry cannot start a test run.

## Find agent conversations

Open the AirStrike checkout in Codex and search history for `AirStrike ·`.
Each new thread title includes the product, stage and work item. Coordinator
titles include the product and request ID. A saved conversation can contain
the assignment prompt, source excerpts and agent reply. It does not give
access to private model reasoning. Earlier temporary threads cannot be restored.

## Execution limits

The [executor](backend/executor/README.md) collects and runs selected tests with
[pytest, Cargo or Playwright Test](backend/runner/README.md). Linux workers isolate
both operations. They can access a read-only source snapshot, a configured package,
private scratch space and private loopback. A product URL or application name
describes the target. It grants no network or machine access.

Use `[[packages]]` in the private configuration to map a test checkout to a
prebuilt directory. The operator supplies the matching build. The server records
its content digest. Use manual observations for external deployments, native
desktops, real devices and privileged operations outside worker capabilities.

## Where to look

| Store | Contents |
| --- | --- |
| AirStrike Git repository | [Development specifications](DIRECTIVES/SPECS/README.md), runtime instructions, [catalogs](backend/methods/README.md), server and frontend |
| Product test Git repository | Analysis, inventory, scope, descriptions, procedures, test code, fixtures, runner profiles and reusable templates |
| Product test directory under `runs/<run-id>/` | Ignored raw evidence, `log.md`, `summary.md`, `summary.html`, `report.md` and `report.html` |
| [PostgreSQL](backend/db/airstrike.sql) | Settings, work status, approvals, run summaries, reports and references to local evidence |

AirStrike creates local commits for managed test assets. Publication is separate.
Keep run output out of Git. A fresh clone restores test assets only.

## Verify a change

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm test --prefix frontend
npm run build --prefix frontend
```

The server integration tests need a disposable database and an account that can
create SQLx test databases. Set `DATABASE_URL` for that separate environment,
then run `cargo test --locked -p airstrike -- --include-ignored`.
Other opt-in tests can start a real runner or use local Codex turns.
Use the [evaluation guide](backend/evaluation/README.md) to compare independent plans.
