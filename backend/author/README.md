# Implement the selected cases

Call `airstrike_author::implement(&stage)` on a frozen product and test snapshot.
It returns proposed files and explicit gaps. The server publishes the files.
Only a user or an enabled user schedule can start a run.

## Give the writer a fixed assignment

1. Select case families in plan order. If a narrower plan excludes a member of
   a family, hold the family for review. Leave its files intact.
2. Supply the original [case](../cases/README.md), resolved variants, shared
   setup and boundary, pinned fixtures and literal rule values. Include only
   permitted product excerpts and selected methods.
3. Assign the complete automated checks. Keep manual observations for the
   named observer. List missing expectations and unimplemented checks.
4. For a procedure, resolve each source revision and step. Write one test with
   shared state and final cleanup. Its observations belong to the journey.

The [writer](src/writer.md) proposes a product operation, native runner, variant
and check IDs, target restrictions and optional fixtures. Rust validates these
against the assignment. One repair round can correct invalid records within
the remaining turn budget. Existing files are never overwritten.

## Inspect the proposed files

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

## Verify the stage

- `cargo test -p airstrike-author` runs deterministic checks.
- `cargo test -p airstrike-author --lib -- --include-ignored` also tests pytest,
  Cargo and Playwright in the Linux worker with Chromium.
- `cargo test -p airstrike-author --test live -- --ignored` uses local Codex and
  a temporary product. The generated tests must catch an off-by-one change.
