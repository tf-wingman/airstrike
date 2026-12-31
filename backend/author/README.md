# Implement the selected cases

Call `airstrike_author::implement(&stage)` on a frozen product and test snapshot.
It returns proposed files and explicit gaps. The server publishes the files.
Only a user or an enabled user schedule can start a run.

## Give the writer a fixed assignment

1. Select case families in plan order. Hold a family for review if the plan
   excludes one of its obligations or changes the inputs recorded for it in
   the design index. Leave its files intact. Human drafts can proceed before
   check links are confirmed.
2. Supply the original [case](../cases/README.md), resolved variants, shared
   setup and boundary, pinned fixtures and literal rule values. Include only
   permitted product excerpts and selected methods.
3. Assign the complete automated checks. Keep manual observations for the
   named observer. List missing expectations and unimplemented checks.
4. For a procedure, resolve each source revision and step. Write one test with
   shared state and final cleanup. Each source's exclusions apply to its own
   actions. The procedure can verify a later effect through another source.
   Its observations belong to the journey.

The [writer](src/writer.md) proposes a product operation, native runner, variant
and check IDs, target restrictions and optional fixtures. Rust validates these
against the assignment. One repair round can correct invalid records within
the remaining turn budget. Existing files are never overwritten.

## Reuse or replace a test

The server supplies `valid_bindings` and `design_digests` from the same Git
snapshot used for review. The writer can restore a missing generated script
under its original profile when the design still matches.

Changing shared setup or a fixture can invalidate an implementation even if
its case revision stays the same. The writer uses the new design digest to
create a separate profile. It preserves the runner, targets, prerequisites
and resource limits. It leaves custom profiles and conflicting limits for review.

## Inspect the proposed files

Generated Cargo manifests with product path dependencies set
`package.metadata.airstrike.use-product-lock = true`. When all those crates
share one source lockfile, AirStrike copies it into the disposable test
directory before collection. Cargo resolves offline and can add the test
crate there. An explicit test lockfile takes precedence. The original
source and test checkouts stay unchanged.

For Rust tests that use `serde_json`, the writer declares version 1 as a
direct dependency. Provision it in the worker's offline Cargo registry.
A product path dependency with that name takes precedence.

| Product test path | Contents |
| --- | --- |
| `tests/<profile>/` | Native test and resolved input rows for one revision and target set |
| `tests/support/` | Shared observation helpers, named by content |
| `fixtures/<profile>/` | Synthetic test inputs |
| `bindings/<profile>.json` | Exact native test ID for each bound variant and its check IDs |
| `profiles/<profile>.json` | [Runner](../runner/README.md) settings and prerequisites |
| `templates/report.json` | Reusable [report](../report/README.md) layout |

The helpers record a check before raising a failed assertion. When a prerequisite
is absent, `probe.blocked` identifies the affected check and the reason.
Rust has no runtime skip. The executor uses the blocked observation even if the
native Rust test returned normally.

Playwright screenshots are off by default. With `TEST_CAPTURE_SCREENSHOTS=1`
in the profile environment, the wrapper can capture the viewport when an
exercise fails. Only the first six selected row and attempt pairs have slots.
Use disposable data. The wrapper masks form inputs and `[data-private]`
elements. Other visible text can still appear in the image.

## Verify the stage

- `cargo test -p airstrike-author` runs deterministic checks.
- `cargo test -p airstrike-author --lib -- --include-ignored` also tests pytest,
  Cargo and Playwright in the Linux worker with Chromium.
- `cargo test -p airstrike-author --test live -- --ignored` uses local Codex and
  a temporary product. The generated tests must catch an off-by-one change.
