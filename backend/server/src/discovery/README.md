# Project discovery

AirStrike can send a small sample of a project to a Target's Agent.
An operator controls this grant on the server. Editing the Target's source
label or supplying a path in chat gives no filesystem access.

## Grant access to one Target

1. Prepare a separate, read-only project snapshot free of credentials and
   private data. Keep it outside AirStrike's state and configuration trees.
   A local Agent adapter can still relay text to a remote model. Review the
   provider's data handling before enabling the connection.
2. Set `source_root` on the existing Target entry in the private operator
   TOML file. For a new entry, remove any top-level `targets = []` first.
   Replace the example UUID and path with the intended Target and snapshot.

   ```toml
   [[targets]]
   id = "01932180-8b30-7858-b6cc-7298ca64bdcd"
   source_root = "/srv/project-snapshots/example"
   ```

3. Restart the server. Linux with `openat2` support is required for local
   source grants. Use absolute paths without symlinks. Each grant pins a
   directory at startup. Restart after replacing the directory or removing
   the grant. Revocation stops future scans and leaves existing provider
   history subject to that provider's retention policy.

A Target without a source grant can still use manually entered definitions
and deterministic tests. Source access and provider connections are separate
operator decisions.

## Limit what the Agent sees

Use a dedicated snapshot containing only files approved for disclosure.
AirStrike skips hidden paths, nested checkouts, common build outputs, links
and selected credential filenames. Discovery never runs Git, build scripts or
commands from a project. It checks nested `.gitignore`, `.ignore` and
`.airstrikeignore` files plus a local `.git/info/exclude` when available.
Global Git settings, parent directories and external worktree metadata are
outside the grant. A malformed or unsafe policy file blocks the scan.

For example, add these Git-style patterns to `.airstrikeignore` in the
snapshot to omit internal records and test fixtures.

```text
/docs/internal/
**/customer-fixtures/
*.local.ts
```

A negation in one policy family cannot override an exclusion in another.
AirStrike also omits files with recognized credential patterns. This screening
is heuristic and cannot identify every secret.

## Interpret the evidence

The Agent receives untrusted JSON containing relative paths, file categories,
toolchain or language hints, byte counts, SHA-256 file digests and selected
lines with their original line numbers. It can cite those lines when suggesting
Resources, Actions, Behaviors and Test Cases. The server rechecks eligibility
and file contents before returning the sample.

Discovery considers up to 16,384 directory entries across ten directory levels
and prioritizes varied file categories. It samples up to 48 files, each at
most 128 KiB. The serialized sample fits in 32 KiB. `truncated` flags omitted
candidates or traversal limits. `abridged` flags a shortened excerpt. A
`sample_digest` identifies the selected evidence only. Record the tested
project revision separately. A missing file or feature in the sample provides
no proof that the project lacks it.
