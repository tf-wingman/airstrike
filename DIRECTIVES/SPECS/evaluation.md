# Evaluate AirStrike against 17 public projects

**Development use only.** Keep this guide and the reference suites out of the discovery agent's inputs. These examples test the design of AirStrike. They supply no product-specific rules to the planner.

For a small first evaluation, choose one operation with a known defect and a corrected build. Have a second agent reconstruct a test from the description. Verify the intended failure and the fix. Remove a prerequisite and confirm that the report shows the gap.

## Two separate evaluations

1. **Start from scratch.** Supply a clean snapshot of permitted product code, public contracts, a user task or change, available targets and a budget. Remove tests, embedded test modules, test fixtures, solution patches, past assessments and access to their history. Restrict file and network access to the allowed inputs. Record any unavoidable exposure.
2. **Maintain an existing suite.** In a separate workspace, supply the native suites, approved companion repositories and CI records. Check whether the plan reuses equivalent assertions, adds missing checks and distinguishes unavailable evidence from missing tests.

Freeze each plan and its case descriptions before showing the evaluator the answers. Grade product discovery, suite design, implementation and execution separately. A correct plan can identify a test that the host cannot run.

## Compare the suite before comparing cases

For each project, choose a bounded product area. Before the trial, have a reviewer identify the critical contracts, negative cases, failure points, required real components, supported variants and known exclusions. Mark which expectations follow from the allowed inputs. Keep this list private to the evaluator.

- Compare the product inventory with independently enumerated operations. Include omissions and aliases.
- Compare the proposed suites by purpose, setup, boundary, methods, cost and run trigger. Allow different layouts that expose the same failures.
- Sample the path from a user action through a state change to the next consumer. Inspect the actual assertion and its position in that path.
- Keep the reason for every extra suite. Reject unnecessary dependencies, unsupported claims of coverage and invented private checks.

A single reference case cannot establish that a complete suite is adequate. The following checks are starting points. Expand the reference set for the area under evaluation. Use fresh, unseen changes after tuning the planner.

## Reference checks

Paths refer to the public checkouts reviewed on 2026-12-31. Each short revision identifies the inspected snapshot. Resolve it to the full commit before a trial. NGINX uses a companion repository for the check.

### Work that can repeat or finish later

| Project and revision | Boundary to look for | Decisive observation and source |
| --- | --- | --- |
| Celery `a81ddb86eb84` | Test result aggregation before adding a live broker and worker. | Duplicate the first of three results. No early callback. One callback with the three results survives a late duplicate. `t/unit/backends/test_redis.py` |
| OpenCode `7daf7e7199f6` | Use persisted child work with a controlled reviewer. | Interrupt delivery after saving the report. Recover twice. One report arrives, nothing stays pending and the reviewer runs once. `packages/core/test/subagent-idle-e2e.test.ts` |
| Airflow `1b81a693c59f` | Use the actual replay journal and a counted tool. | Interrupt after the call is recorded. Retry from that journal. The previous output returns without a second external effect. `providers/common/ai/tests/unit/common/ai/durable/test_openai_agents.py` |
| Odoo `98e979869aed` | Use the installed payment module and replace the provider reply. | The refund record must have the provider ID **before** queued processing. `addons/payment_stripe/tests/test_refund_flows.py` |
| ClickHouse `ab9f1de451db` | Control the storage response and inspect request metadata. | Lose the conditional write reply. Verify the same token on retry. Reject a different writer's identical bytes. `src/IO/tests/gtest_writebuffer_s3.cpp` |

### Shared state, permissions and resource lifetime

| Project and revision | Boundary to look for | Decisive observation and source |
| --- | --- | --- |
| PostgreSQL `8a892d6cbd1e` | Use a real server with injection support and concurrent sessions. | Pause commit. Check that slot creation waits. Resume. The slot snapshot and a new reader must see the committed rows. `src/test/recovery/t/057_snapshot_commit_race.pl` |
| Redis `2c5cf6da318c` | Use two clients on one server. | Revoke key access between queueing and execution. Check refusal, unchanged value and two refusals in one audit entry. `tests/unit/acl.tcl` |
| NGINX `bf52e2adfa31` | Use a real proxy and a delayed local upstream with numbered replies. | Two waiters time out on the cache lock. Replies 2 and 3 can arrive in either order. A later read still returns reply 1. `nginx/nginx-tests` at `e58585462434`, `proxy_cache_lock.t` |
| Kafka `53afea8b2cd6` | Generate authorization scenarios against the authorizer. | A matching prefix deny overrides any matching allows. Keep the failing seed and subjects. `metadata/src/test/java/org/apache/kafka/metadata/authorizer/StandardAuthorizerPropertyTest.java` |
| SQLite `59a3e7b62630` | Inject an I/O failure in the backup operation. | The step reports the error before the destination handle does. Check finish status and integrity after reopening. `test/backup_ioerr.test` |
| CPython `6cb085117b7d` | Combine the event loop with a controlled socket failure. | After a blocked receive fails, the exception must be released without help from cyclic collection. `Lib/test/test_asyncio/test_selector_events.py` |
| VeraCrypt `39a1287b0f8f` | Inspect the real Linux child process. | Neither service pipe reaches the child. Require both the success marker and the expected process exit code 1. `Tests/test_linux_service_inheritance.py` |

### Public contracts and the next consumer

| Project and revision | Boundary to look for | Decisive observation and source |
| --- | --- | --- |
| Sentry `fb91ed0a6825` | Send the update and read the saved key again. | Omitting the limit preserves both fields. Explicit null clears both. Each request returns HTTP 200. `tests/sentry/core/endpoints/test_project_key_details.py` |
| FastAPI `0a3e1fb45763` | Build a real schema in process. | Register 129 models with distinct defaults against a 128-entry cache. Each path retains its own default. `tests/test_multiple_parameter_models.py` |
| Elasticsearch `b1e4fb6d44f4` | Compare incremental and whole-request parsing. | A partial chunk can lack a final newline. At completion both modes must reject it. `server/src/test/java/org/elasticsearch/action/bulk/BulkRequestParserTests.java` |
| FFmpeg `bb18a56c460c` | Pair a media probe with a separate decoder check. | Distinguish animated and static PNG after large metadata. Check the six decoded frames independently. `tests/fate/apng.mak` |
| Rust `777ad9f3efe2` | Compile a failing input, inspect the diagnostic and exercise its suggested edit. | Apply both expected discard bindings. Compare the edited source and compile it again. `tests/ui/lint/dropping_copy_types-issue-125189.rs` and its expected files. |

## Repeatability and failure detection

Pin product and test revisions, fixtures, permissions, host capabilities, costs, extractor, catalogs, prompts, model, effort and limits. For calibration, start three independent assessments from empty state. This is a proposed evaluation budget. Routine planning does not need three copies.

| Check | Evaluation rule |
| --- | --- |
| Critical behavior | For each run, count matched obligations out of those assessable. Match the actor, action, variant, timing and expected effect. List every miss. Report unassessable items separately with reasons. |
| Stability | Compare [obligation identities](workflow.md) across runs. Divide common selected IDs by all IDs selected in either run. Report the lowest pair score. Two empty sets provide no evidence. List conflicting expectations and changes of method or boundary separately. |
| Reconstruction | Use the [fresh writer test](cases.md). Verify the resulting assertions against the same cases and a known failure where available. |
| Detection | Require the intended check to fail on the faulty build and pass on the corrected build. A different error gives no credit. Report cases without a reproducible defect separately. |
| Cost | Compare discovered, selected, collected, observed and completed work at equal budgets. Distinguish elapsed time, total runner time, agent spend and review effort. |
| Replay | Run the deterministic selector twice on identical saved inputs. Require identical decisions and omissions. Parse the same evidence twice with the same profile. Require identical facts and ordering. |

Require every assessable critical behavior in each design. Record missing execution capacity separately. Investigate a missed requirement even when all three plans agree. Do not set a numerical target for optional work without measurements.

## Check AirStrike's own behavior

Use small controlled fixtures to check the platform before interpreting planner scores.

| Change to the fixture | Required result |
| --- | --- |
| Supply a known test ID, then a filter that matches nothing. | Find the known ID once. Report the second selection as empty. |
| Hide a companion repository or remove a required plugin. | Distinguish unknown test content from a blocked execution. Preserve the affected obligation. |
| Replace a saved-state assertion with a page-load check. | Reopen the missing observation even if the native test passes. |
| Change a case while a writer is working from the old revision. | Refuse the stale binding for the new case. Retain the original context. |
| Interrupt delivery after saving a worker result. Recover twice. | Deliver one result. Do not repeat the completed operation. |
| Remove a required variant from a suite. | Show the release gap. Refuse to substitute a pass from a different configuration. |
| Claim pairwise coverage for a sample with missing feasible pairs. | Name the uncovered pairs and reject the claim. |
| Supply an assertion failure followed by a passing retry. | Show both attempts. A parser correction must preserve the original evidence. |
| Fail a prerequisite on one target. | Block dependent work. Preserve results from independent assignments. |
| Stop a runner after it reports a failed assertion and before it releases a service. | Keep the failure. Attempt to release the recorded service. If release is uncertain, block work that needs the same resource. |
| Share a fixture across two tests in one runner invocation. | Allow the final consumer to finish before release. Avoid duplicate cleanup. |

## Why agreement alone is insufficient

An earlier planning exercise used CPython's `textwrap.shorten`. Three independent plans had eight examples each. Each found five of six sampled behaviors. All three missed a wrong result for a zero-length string. Each had tested whitespace that becomes empty.

After the instructions separated those inputs, three fresh plans detected the fault with the same budget. This was one artificial fault on one function. The revised rule used knowledge of the miss. The full 17-project evaluation remains to be run.
