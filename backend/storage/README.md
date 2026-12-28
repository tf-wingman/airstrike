# AirStrike PostgreSQL adapter

## Run the storage checks

With the [local PostgreSQL prerequisites](../db/README.md) and Rust installed,
run `backend/storage/check.sh` from the repository root. The script creates
a temporary PostgreSQL cluster, applies embedded migrations, runs Rust tests
with a restricted service login, then stops and removes that cluster. It uses a
private Unix socket and ignores existing development database URLs.

Run `cargo test --locked -p airstrike-storage --lib` for unit tests alone.
Integration tests return early unless `AIRSTRIKE_TEST_DATABASE_URL` is set.
For a manually managed **disposable** cluster, set this variable to the
restricted service URL and `AIRSTRIKE_TEST_MIGRATION_URL` to the owner URL.
Tests apply all migrations and create persistent fixture data there.
Keep both credentials outside version control.

## Write paths

- Install the schema with `Store::migrate`. Use a restricted login with
  `Store::connect`. The pool rejects the schema owner and roles that can
  bypass row security. Register principals from server configuration.
- Resolve the authenticated actor before constructing a `Scope`. Every
  transaction sets the actor and Target locally and verifies membership.
  A read sees a consistent snapshot. Mutations take a Target advisory lock
  before reading mutable state. Keep callbacks synchronous and free of
  external calls.
- `Command` identifies a mutation by actor, Target, operation and idempotency
  key. Include resource IDs in the operation and supply the original request
  body. The transaction records the outcome with the state change. A retry
  using different input fails.
- For external actions, validate first and call `Scope::begin_effect`.
  Dispatch only when it returns `Ok(None)`. Call `finish_effect` with a
  serializable outcome including expected errors. If the process loses the
  outcome, the pending key blocks repeat dispatch. Verify the external state
  before deliberately starting a new action.
- A scheduler acquires one lease per Target. Use the `Scope` returned by
  `with_lease` on every scheduler write. Renew it regularly and release it
  after draining workers. The database clock and a monotonically increasing
  generation protect against late receipts.
- The operator maps binding aliases to stable Host identities with
  `with_bindings`. A bound Host remains dedicated when disabled or archived.
  An owner can remove its binding while the Target is active and no run or
  quarantined job still needs it. If a profile now refers to another Host,
  explicitly clear or replace the binding. Verified incident resolution releases the
  affected job without rewriting the original run.
- Logs and events use independent forward cursors. Pass the returned
  `next` value to the next request, preserving any job or attempt filters.
  Sequence numbers can have gaps. Store evidence bytes privately and publish
  the verified metadata using a stable producer key for each step attachment.
  Use `executor_events` for incident diagnostics. It filters the source in
  PostgreSQL before pagination so worker streams stay out of that sample.

## Coordinator iterations

`Scope::create_iteration_run` records the first Run and a wait for its
running user message in one transaction. After restart, recover only a
`waiting_iteration`. The requester or a Target owner can inspect that wait.
Use `run_status` to poll without loading the plan or attempt history.

Before a second provider call, verify external grants against the saved
digest and claim the review with `claim_iteration`. Only the original
requester with the same role can claim it, once the first Run has finished
and the Target revision still matches. Proceed only on `Ok(Some(...))`
and recheck the returned digest. A claimed review may already have reached
the provider, so a restart leaves it for reconciliation.

Use a distinct command operation for a follow-up. Include the first Run ID
as its parent, retain the launch scope and grant digest, and use the next
Target revision. The child launch consumes the claim atomically. A terminal
message blocks further launches. `interrupt_iteration` cancels an outstanding
wait or review and leaves existing Runs under their own controls.
