# Native runner profiles

The campaign worker authorizes the target, runs collection in isolation and selects exact test IDs. The adapter builds argument lists and parses output. The native framework runs fixtures and assertions.

## Product test repository

Save one profile in `profiles/api.json`. Version 1 selects the built-in parser for the named runner.

```json
{
  "schema_version": 1,
  "id": "api",
  "runner": "pytest",
  "args": ["tests/api"],
  "timeout_secs": 60
}
```

Save the bindings in `bindings/api.json`. One native ID identifies one case revision and variant within a profile. Give each variant one applicable binding per target.

```json
[
  {
    "profile_id": "api",
    "case_id": "rename",
    "revision": 1,
    "variant_id": "viewer",
    "native_id": "tests/api/test_documents.py::test_rename[viewer]",
    "check_ids": ["status", "saved"]
  }
]
```

| Runner | Optional `args` | Native ID example | Evidence |
| --- | --- | --- | --- |
| `pytest` | Paths to test directories or Python files | `tests/api/test_documents.py::test_rename[viewer]` | JUnit XML. Keep the call and teardown outcomes separate. |
| `cargo` | `--manifest-path tests/unit/Cargo.toml`, `-p package` and one of `--lib` (default), `--bin name` or `--test name` | `documents::rename` | Rust test harness output. Select one package and binary per profile. |
| `playwright` | `--config tests/ui/playwright.config.js`, `--project name` | `[chromium] › docs.spec.js › rename` | JSON reporter. Omit the project prefix for unnamed projects. Use a version with `--test-list`. |

- The default timeout is 300 seconds. The worker also applies campaign limits. Each runner uses one test worker per invocation. Playwright accepts a `retries` count, which defaults to zero.
- `targets` narrows the approved target IDs. An empty list uses all selected targets. `prerequisites` lists required capability IDs. `resources` lists exclusive resource IDs. `depends_on` lists profiles that must pass on the same target.
- `env` supplies nonsecret `TEST_*` strings. The worker supplies available source and package paths in `AIRSTRIKE_SOURCE` and `AIRSTRIKE_PRODUCT`. Keep credentials out of all test assets and evidence.

## Playwright failure screenshots

Screenshots are off by default. For a test page with no sensitive content, set `"env": {"TEST_CAPTURE_SCREENSHOTS": "1"}` in the Playwright profile. The generated probe can save a screenshot when the test fails. The worker only accepts the first six combinations of selected test and attempt, in test-list order with retries adjacent.

The worker reserves `screenshot-<row>-<attempt>.png` under the output directory. Both numbers start at 1. An attachment name in the Playwright report cannot authorize access to a file.

## Record a check

Append one UTF-8 JSON object per line to the file named by `AIRSTRIKE_EVENTS`. Flush the observation before the corresponding assertion. Keep the native assertion in the test. A native pass alone leaves individual checks unverified.

```jsonl
{"native_id":"tests/api/test_documents.py::test_rename[viewer]","started":true}
{"native_id":"tests/api/test_documents.py::test_rename[viewer]","step_id":"create","capture":"id","actual":42}
{"native_id":"tests/api/test_documents.py::test_rename[viewer]","step_id":"rename","check_id":"status","actual":403,"outcome":"passed"}
{"native_id":"tests/api/test_documents.py::test_rename[viewer]","step_id":"read","check_id":"saved","actual":"Final","outcome":"failed","reason":"Expected Draft"}
```

The start and capture lines are optional. The capture supplies `create.id` for a later `$output` expectation. Each observation needs its actual value, including explicit JSON `null` when applicable.

Use `attempt` to identify a native retry. Start at 1. With Playwright, use `testInfo.retry + 1`. If the test generates inputs, `trials` is a cumulative count within this attempt. The worker stores each attempt separately.

## Verify the adapters

Run `cargo test -p airstrike-runner` for parser and selection tests. On a Linux worker with the three runners installed, run `cargo test -p airstrike-runner --test native -- --ignored`. Each fixture includes a test outside the selection that would fail if executed.
