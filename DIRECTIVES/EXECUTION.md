# Test Executors

A Test Executor is a core deterministic Program. It accepts one frozen plan,
coordinates work across dedicated hosts and owns the environment from
reservation through verified release. Delegating a step to a worker does
not transfer accountability to the Test Case.

## Run and job controls

| Command or event | Core behavior |
| --- | --- |
| Start | Authenticate and recheck the Target and plan. A run launch creates a job per assignment. Starting a ready job queues it within that run. Deduplicate repeated requests |
| Stop | Pause admission for the specified job or run. Let in-flight work reach a safe boundary. Continue ownership checks and necessary cleanup |
| Resume | Reconcile receipts, grants, leases, versions and environment before scheduling remaining work under the same job identity |
| Abort | Close admission permanently for this job or run, request interruption, preserve partial results, clean up and account for unstarted work |
| Retry | For a safely repeatable infrastructure error in an open run, create a linked attempt if the plan permits. For completed or aborted work, a product failure or a new sample, create a linked scoped rerun |
| Worker lost | Suspend affected resources, reconcile the original attempt and continue provably independent work |
| Collect again | Fetch or verify existing receipts by identity without launching a case |
| Finish | Publish the accounting cutoff, missing evidence and outstanding incidents. Keep unresolved resources quarantined |
| Rerun | Create a linked new run with explicit scope and input differences. Keep prior results accessible |

Show run lifecycle separately from case outcomes. A finished or aborted run
can still have an open recovery incident. A new connection to a client or Agent
has no effect on run ownership. Concurrent commands use revisions so an old
resume cannot reopen an aborted job or run.

Stop is resumable. A queued job can stop immediately. An in-flight job
finishes its current indivisible operation or reaches a supported checkpoint.
If the last step completes first, report completion. Resume only from a
verified boundary or checkpoint. If the saved state cannot
be restored safely, explain the blocker and offer a safe retry when possible.

A run-level stop also prevents individual dispatch. Resuming a run respects
jobs stopped individually. Aborting one job blocks work that depends on its
missing output. It leaves unrelated work and shared prerequisites intact.
Before any retry, reconcile uncertain effects and verify the starting state.
An aborted job retains its history even after a successful rerun.

## Scheduling and allocation

1. Validate prerequisites against actual outputs. A passed refusal cannot
   supply a missing session. Track order-only edges separately from required
   state, data dependencies and unconditional cleanup duties.
2. Select eligible resources from the [Target's inventory](TARGETS.md).
   Recheck enrollment, health, capability freshness, grants, capacity and
   topology. Record why candidates failed. Distinguish temporary contention
   from absence of any valid placement. Queue with a reason and a wake
   condition. At the declared cutoff account for unresolved dependencies.
3. Process ready work in a declared priority order with aging and a stable
   tie-breaker. Record the observed inputs to each placement decision.
   Completion order can vary. No scheduling choice changes expected results.
4. Acquire a compatible set of claims atomically for a phase. Avoid waiting
   indefinitely with a partial allocation. Account for declared dependencies,
   reusable capacity, shared read access, private allocations and exclusive
   locks. Treat unknown conflicts as exclusive. Reserve installation and
   host-wide inventory checks accordingly.
5. Issue a time-limited lease with a monotonically increasing ownership
   generation. Require it at dispatch, renewal, result submission and the
   point that performs each effect. Reject stale writers. Retain late receipts
   for reconciliation without accepting stale authority.

For example, an enrolled 16 GiB host with 4 GiB reserved for the environment
can admit three private 4 GiB jobs if all other constraints permit. A global
installer lock can still serialize the jobs. Start with exclusive host access
when isolation is unknown. Permit same-Target parallel work after verifying
private directories, accounts, ports, process identities and observation
boundaries. Test deliberate concurrency with named actors, synchronization
and expected outcomes. Accidental overlap proves nothing about a race.

## One assignment

- **Prepare.** Capture the baseline. Build or fetch pinned artifacts, verify
  platform and digest, stage dependencies, restore the designated fixture
  and check the initial state. Separate build, install and fixture receipts.
  A shared build failure blocks dependent cases once per affected identity.
- **Bind.** Give the runner an isolated workspace, approved handles, fixture
  identity, selected inputs, step and assertion IDs, deadline, cancellation signal
  and evidence channel. Resolve secrets only at the authorized operation.
  Prepare each independent trial from its declared starting state.
- **Exercise.** Record intent, validation, dispatch, start, observations and
  exit as separate events. The case performs scenario operations. Resource
  changes caused by the product are observed and attributed to this attempt.
  A case cannot allocate hosts, change grants or certify its own cleanup.
- **Collect.** Persist evidence as it becomes available. Validate the final
  manifest and detect truncation, duplicates and missing observations. Capture
  volatile state before teardown where safe. Loss of a collector must not
  prevent necessary cleanup.
- **Restore.** Run cleanup on success, error, cancellation and partial setup.
  Verify ownership before stopping a process or releasing a resource. Check
  parent and child identities, compare the environment with the baseline
  and account for concurrent owners. Verify host restoration after the last
  relevant job. Preserve unexplained changes and quarantine affected scope.

## Delivery and failure semantics

Persist dispatch intent and work identity together before sending. A worker
deduplicates deliveries using the same attempt ID and payload digest. A
duplicate returns known state. A conflicting payload is rejected. An actual
authorized retry receives a new attempt ID linked to its predecessor.

A lost SSH reply can mean that a command is still running. Reconnect and
check the worker journal, native identity and receipts. Do not assume that
silence proves failure or retry a possibly completed effect. A PID, path,
display name or missing UI entry is insufficient proof. Use process start
identity, device ancestry, session identity or equivalent native evidence.

Lease expiry removes authority to initiate work. It does not prove a previous
process has stopped. If a remote effect cannot enforce ownership generations,
block reassignment until the old worker is fenced off or verified stopped and
the environment reconciled. After a coordinator restart reconstruct ownership
from durable state before accepting fresh dispatches. This distinction follows
the lease failure analysis at
https://builder.aws.com/content/3Ev0vH0hfkcUizISUWYTvHibtcp/leader-election-in-distributed-systems

Allow an infrastructure retry only under a declared rule with a verified
safe starting state. Never turn a product contradiction into a transient
infrastructure error. If the original trial already produced a valid response,
a second response is a distinct sample. Keep unplanned samples as supplemental
evidence outside the official trial count and score. Only an authorized trial
in the frozen protocol may contribute to that score. Preserve the original
failure and escalate uncertain or exhausted recovery with the evidence so far.

## Faults the Executor must withstand

- Crash after reserving resources, after dispatch and during teardown.
  Reconciliation must distinguish all three without double-launching a case.
- Lose a worker heartbeat while it can still mutate the environment. A second
  worker cannot take over that resource merely by acquiring a newer lease.
- Reuse a process identifier for unrelated work. Recovery leaves that process
  untouched and records the identity mismatch.
- Abort after partial acquisition. Cleanup still accounts for every acquired
  handle and the report lists the work never attempted.
