# Scope planner

The planner reads the frozen product assessment and inventory. It reads the upstream test inventory only when the user allows that access. It proposes one file, `scope/plan.json`, in the product test repository.

## How to read the plan

- An **obligation** identifies an operation, actor, variant, initial state, event and observation point. Its ID excludes expected and prohibited effects. Incompatible claims about the same observation need a decision.
- **Include** records a candidate. **Selected** means that its method can observe the required facts and its estimate fits the budget. Only selected obligations go to case design.
- A missing host or fixture can block execution. Keep a known behavior in the design and list its prerequisites. If the expected behavior is disputed, request a decision.
- **Required** survives an omission. Review `required_obligations` against `selected` to see which required checks did not reach design. A missing operation or an unanswered question is a gap.
- **Defer** needs a reason, owner and return condition. A temporary exclusion of an unreliable test also needs a repair reference. Supply these in the project notes or scope instruction.
- The planner shortlists existing tests by name and path. It includes the inspector's findings for their suites. Match each assertion to the specific test and observation time. A suite owner or external reference cannot establish coverage. The plan counts distinct companion references without source evidence.
- On a later assessment, the planner can reuse an unchanged observation by ID. AirStrike copies the full record, preserves its suite and applies the current budget. Changing the source revision, product facts or scope instruction requires a new decision. For each matching operation, the planner receives the previous required checks' identity fields so it can preserve applicable IDs while it reviews current evidence.
- If the turn limit prevents a full reassessment, the planner reviews unresolved tasks first. For tasks that receive no worker, it keeps matching supported checks with a time estimate. The plan identifies the shortfall. It never counts a retained decision as a test result.

## Budget

One case family shares the same operation, suite, event, method, implementation and boundary. The actor, inputs and observations can differ. Each estimate covers the whole family, including setup and cleanup. The planner reserves the highest estimate among selected members once. An unpriced proposal stays visible.

The selector takes required work first. It ranks optional work by consequence, direct impact, number of uncovered obligations at that priority, additional runner seconds and stable ID. The same saved proposals and limits yield the same selection. Agent judgment can differ across new assessments.

## Verification

Run `cargo test -p airstrike-planner` for offline tests. To use one local Codex turn on synthetic evidence, run `cargo test -p airstrike-planner live_scope -- --ignored`. The live check requires both a successful edit and a refusal in the proposed scope.
