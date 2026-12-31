# Derive a suite from product evidence

Use these rules when the project has no tests, when test access is restricted, and when assessing a product independently of its tests. A rule applies only when the target supplies its trigger. Keep the reason for each selection.

## Start from a user task

1. Identify an operation the user or another program can invoke. Trace its public inputs to the decision that changes the result. Follow writes, other readers and background work until the outcome is observable.
2. Record the promise and its source. Use a public contract, a documented example, an accepted decision or a confirmed regression. If only the implementation supplies the answer, label it current behavior. Preserve disagreements.
3. Describe a plausible wrong implementation. State which observation would expose it. If the proposed check would still pass, change the input or add the missing observation.
4. Select the smallest environment that can produce and observe that difference. Identify the dependency to replace and the behavior that remains unverified.
5. Group checks by product task. Share fixtures and reset state between independent cases. Reserve a full user journey for a risk that crosses boundaries.

## Select additional questions by evidence

| Signal in the product | Test to derive | Evidence that distinguishes a failure |
| --- | --- | --- |
| Form, public request and saved value | Trace the field across all three. Compare omission, explicit clearing, valid update and refusal where allowed. | Capture the request. Read the saved value in a fresh session. A rendered form proves only display. |
| API returns a batch or accepts future work | Separate request acceptance, individual outcomes and durable effects. Vary one item. | Check each ID, state and error. Count successful and failed items independently of transport status. |
| Normalization, parser or bounded cache | Separate empty input from input that becomes empty. Cross a read or capacity limit with distinct values. | Check identity and order after conversion, retry or eviction. Where applicable, verify the next consumer can use the output. |
| Resource acquired or ownership transferred | Trace each handle, lock, temporary object and child process on success, failure and retry. | Observe release independently at the required time, before test cleanup can hide a leak. |
| Persisted work followed by delivery | Locate the write, external effect and acknowledgement. Select a meaningful interruption between them and a duplicate or retry. | Check state before recovery and after repeated recovery. Count external calls and lasting effects separately. |
| Multiple actors or repeated permission checks | Change the governing state between checks. Control the order of competing actions and observe that order. | Check allowed result orderings, refusals, unrelated state and a subsequent independent read. |
| Two implementations or an optimized path | Run equivalent inputs and one control that selects the other path. | Compare outputs. If path choice is a requirement, observe the plan or branch as well. |
| Interacting configuration or optional extension | Identify supported choices, defaults and invalid requests. Compare a minimal installation and relevant added capabilities. | Verify the actual build flags, loaded modules and selected cases. Reuse parameter rows across distinct checks. |
| Versioned data or a shipping package | Start with an earlier supported artifact. Install, upgrade and read existing data. Use mixed versions only when supported. | Check the package identity, retained data and required compatibility behavior on the actual target. |

For small finite schedules, enumerate feasible orders that preserve each actor's own order. For larger ones, name the selected conflict and control orders. Record the omissions. Wait for an observable state with a justified deadline. Keep a setup timeout separate from an incorrect product response.

## Select a method

Start with one concrete example that would fail for the stated reason. Keep known failures as named regression cases. Use another method when it adds evidence.

| Evidence in the product | Selection rule |
| --- | --- |
| A few rules determine the outcome | Use a decision table. Include the row where one condition changes the result. |
| Many values must obey one independent rule | Generate values and check the property. Keep fixed examples if a constant wrong answer could satisfy the property. |
| Incremental state or a complex operation sequence | Compare each visible state with a simpler model or full recomputation. Use operations whose order changes the result. |
| A trusted reference, stable output or equivalent transformation | Compare implementations, compare with a reviewed reference file or check the expected relation between transformed inputs. Never refresh a reference solely because a comparison failed. |
| Supported options interact | Run all feasible rows when cheap. Otherwise preserve required rows, then consider pairwise coverage. Add higher-order combinations for a known interaction. |
| Many input forms reach a parser | Start with a small valid and invalid corpus. Add bounded fuzzing when a failure can be detected and replayed. Save the input that exposes it. |
| A confirmed defect has reproducible builds | Run the same check on both builds. The intended check must fail before the fix and pass after it. A setup failure cannot demonstrate detection. |

For example, five jobs can cover each of four language versions and each of five databases at least once. With no constraints, two-factor pairwise coverage requires all 20 combinations. If only five jobs fit, report a sample. Keep missing pairs visible.

## Select the test boundary

| If the claim depends on | Start with | Expand only when |
| --- | --- | --- |
| A calculation or parser | Direct calls, a small fixed example and a boundary value | Many inputs share a rule or an independent reference can expose more failures. |
| Serialization, routing or interface policy | The actual interface with a controlled neighbor | A producer and consumer must agree on the wire or across versions. |
| Commit, lock or ownership | The real component that enforces the rule | A second reader, process or restart is needed to observe the result. |
| User interaction | Component events and recorded responses | The failure depends on actual navigation, submission, rendering or saved work. |
| Failure and recovery | One controlled interruption at a named checkpoint | Simulated time or local failure cannot demonstrate the real process or network behavior. |
| Performance or resource use | A repeatable workload and a relevant measured quantity | The product defines a baseline or decision rule that requires repeated comparisons. |

Record the metric, workload, environment and comparison rule before claiming a performance regression. A stress workload alone sets no performance threshold. Testing experiment assignment and telemetry does not establish the outcome of a live experiment.

## Know when to stop

Stop at the first boundary that exposes the named failure. Add another layer only for a different risk. Keep the supported options and required omissions visible even if the budget permits one example.

A missing capability produces a gap. An unknown requirement produces a question. A new suite must not imply that an agent discovered undisclosed tests, private infrastructure or undocumented release policy.
