# Source discovery

Call `scan(root, &options)` on a read-only, isolated snapshot. Record its repository, revision and permitted scope with the result. The scanner reads files locally. It does not compile code, import modules, start runners or contact repositories.

## Separate the two passes

1. Use the default `blind = true` for product discovery. This skips recognized test paths, fixtures, CI and patches. It masks recognized inline tests and credential-like lines. An uncertain embedded test boundary can hide the rest of a file. Inspect the gaps.
   If a product keeps requirements under `specs/`, name that directory or its document in `include`. Only Markdown, AsciiDoc and reStructuredText outside other test paths qualify.
2. For a controlled blind evaluation, also remove test artifacts, prior assessments and solution files from the supplied snapshot. File patterns cannot identify every custom suite or secret. Use explicit exclusions for product-specific paths.
3. Only when the user grants test access, scan separately with `blind = false`. Read the existing tests, companion references, CI files and gaps from that pass. Keep this evidence out of the independent product assessment.

## Read the index

| Record | Use |
| --- | --- |
| `files` | Authorized text paths, roles, language, size, line count and content digest. |
| `surfaces` | Candidate operations with stable IDs, declarations, static aliases, source anchors and available caller references. Moving a declaration to another line preserves its ID. |
| `symbols` | Additional declarations, including private helpers, enum values and UI controls. These do not each need a scope decision. |
| `tests` | Candidate native IDs, fixtures, checks, variants, method hints and limitations. Collection and execution remain unverified. |
| `companions` | Evidence of possible external suites. A referenced job supplies no proof of access, checks or results. |
| `gaps` | Skipped, unreadable, ambiguous or unexamined inputs. Sensitive paths and blind exclusions use aggregate counts. |

Use `batches(size)` to partition all operation candidates. Call `excerpt(root, &index, path, line, radius)` with the backend's stored index for that assignment. Lines start at 1. The reader rejects unknown paths, links and changed content, then reapplies the evidence filter.

## Boundaries

- Scope uses snapshot-relative paths and globs. Exclusions win. The scanner also applies local `.gitignore` and `.ignore` rules. Its default limits are 150,000 file reads, 2 MiB per file and 512 MiB total.
- Rust discovery uses syntax and explicit registrations. Other extractors use declarations, manifests or local patterns. Dynamic dispatch, generated symbols, target-specific builds and overloads require further evidence. Treat callers as static references.
- Slint and QML controls retain labels and callback links. Rust callback aliases require observed methods and a unique matching Slint declaration.
- Test discovery recognizes common native patterns, including pytest, Cargo, Playwright, JUnit, GoogleTest, Go, Tcl and TAP. Recognition does not install or select execution adapters.
- `ExecutionScope` filters paths for tracked build inputs. It cannot authorize agent reads or inspect file content. `redact` masks common credential formats in selected text. Never supply secrets as prompt input.
