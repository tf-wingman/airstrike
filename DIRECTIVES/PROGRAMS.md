# Program Tree and editing rights

See the [Program catalog](PROGRAM_CATALOG.md) for the full list of
deterministic Programs and probabilistic AI Agents, their callers and outputs.

A Program is a named participant with a versioned contract. **How it works,
who owns it and what it may do are independent decisions.** A deterministic
parser can be editable. A review Agent can be read-only. Calling a
Program deterministic describes its procedure. The environment it observes
can still change.

## Supervision within one Target

This example shows an Agent-led testing effort. Each branch runs only when
needed. The Coordinator is an AI Agent. The Results Coordinator is a
deterministic Program that can finish processing a run without the Agent.

```text
Human owner and delegated reviewers
└── Coordinator (AI)
    ├── Discovery Agent (AI)
    ├── Specification Agent (AI)
    ├── Case Author (AI)
    ├── Program Author (AI)
    ├── Plan Compiler
    ├── Test Executor
    │   ├── Scheduler
    │   ├── Resource Allocator
    │   ├── Build Worker
    │   ├── Environment Manager
    │   ├── Case Runner
    │   │   ├── Scripted Test Case
    │   │   └── Test Driver (AI)
    │   └── Recovery Controller
    │       ├── Recovery Procedure
    │       └── Solver of Last Resort (AI)
    ├── Results Coordinator
    │   ├── Result Collector
    │   ├── Result Parser
    │   ├── Judge (AI)
    │   ├── Evaluator
    │   └── Report Renderer
    ├── Analyst (AI)
    └── Incident Reviewer (AI)
```

Three core Programs also serve requests across these branches. The backend
invokes the Access Controller for protected operations, the Resource Registrar
for enrollment and capability checks, and the Evidence Recorder for durable
receipts. They remain available to a scripted run with no connected Agent.

The tree answers who assigns work and receives the outcome. An invocation
has one supervising invocation or a recorded root request. The human sets
policy and can inspect, suspend or revoke delegation. The Coordinator can
revise working expectations, dispatch case authors and start successive runs
without a user turn between rounds. The backend checks authority on every
request. An accepted run survives the loss of the Coordinator's thread.

Dependencies form a separate graph. A build can supply several cases and one
case can supply several reports. Do not duplicate a build or inherit scheduling
order from the tree. Forbid cycles in required work. Bound dynamic delegation
by allowed roles, depth, fan-out and the parent deadline. Automation,
a human or a schedule may invoke an authorized deterministic workflow directly.

## Release and Target ownership

| Class | Examples | How it changes | What a Target may do |
| --- | --- | --- | --- |
| Core | Authorization, enrollment, compiler, scheduler, Test Executor, lease and recovery controllers, evidence ledger, official decision rules | Reviewed AirStrike code commit and release | Inspect version, configure documented inputs and invoke. No replacement or editable fork in a core role |
| Shipped default | Result collector, format parser, summary template, report renderer, starter Agent instructions | AirStrike commit and release | Use a pinned revision or clone an extension into this Target |
| Target Program | Custom parser, template, case implementation, Agent instructions or approved recovery procedure | New Target revision through the service | Edit a draft, test, activate, retire or restore a previous revision |
| Agent instance | A local provider thread acting in a configured role | Target-scoped configuration and conversation events | Select model, effort and grants, inspect activity and stop |

An Agent instance runs a pinned instruction revision. It cannot edit its own
effective permissions. The default implementation of an extension remains
available after a clone is activated. Policy enforcement, binding checks,
canonical receipt capture and official result aggregation stay in core.
A collector can gather additional evidence. It cannot hide a core receipt.
A template can change presentation. It cannot change an assertion outcome.

## Contracts at the boundaries

A Program revision declares role, execution kind, compatible contract version,
input and output schemas, required grants, resource demands, possible effects,
timeouts, retry limits, cancellation behavior, evidence and implementation
digest. Resolve dependencies to immutable revisions. Reject incompatible
substitutions before dispatch. A role grants no ambient operating system access.

An invocation carries Target, actor, parent, request ID, pinned revision,
purpose, permitted handles, deadline and retry state. When relevant it
also carries run, assignment, trial and attempt IDs. Outputs identify their
source and can include typed observations, evidence references, proposed edits
and incidents. Validate output before accepting it. Keep invalid output as
restricted diagnostic evidence with a reason.

| Participant | Consumes | May return or request | Kept outside its authority |
| --- | --- | --- | --- |
| Coordinator, Discovery Agent and Specification Agent | Authorized source view, user decisions and prior results | Working revisions, cited assumptions and requests to run | New grants, implicit host enrollment, claiming user approval |
| Case Author and Program Author | Working matrix, gaps, reusable adapters and extension contracts | Runnable cases, mappings, fixtures and Target extensions | Rewriting a frozen expectation or replacing core |
| Test Executor | Accepted plan and verified resources | Allocations, prepared handles, receipts and release proofs | Deciding what the product should promise |
| Case Runner, Scripted Test Case and Test Driver | One prepared scenario and permitted interfaces | Operations and observations for assigned assertions | Host provisioning, allocation, final report or verdict |
| Result Collector and Result Parser | Allowlisted evidence and schema | Attributed raw files and typed facts | Changing originals or silently dropping planned assertions |
| Judge | Frozen rubric and permitted sample | Structured grade, citations or abstention | Mutating the Target or counting its own votes |
| Report Renderer and Analyst | Results and authorized evidence | Views, explanations and proposed investigations | Altering canonical records |
| Solver of Last Resort and Incident Reviewer | A bounded incident record | Recovery requests or a separate change proposal | Authorizing their own escalation or modifying core |

## Clone, validate and activate

1. Select a released extension revision or an existing Target revision.
   Clone to a new Target identity. Preserve source ID, digest, contract
   version and author. Nothing writes back to the source.
2. A human or authorized Agent edits the draft. Show a diff of content,
   grants, dependencies and affected mappings. Save against a known base
   revision. Reject conflicting edits and offer reconciliation.
3. Validate schemas, limits and role compatibility. Run fixture checks in
   isolation. For parsers, compare output against known good, malformed,
   truncated and contradictory records. Show changes to verdict inputs.
   For templates, verify required totals, labels and escaping.
4. A user or authorized Agent can activate a validated Target revision
   within existing grants. Activation records who changed the binding.
   User approval is separate. In-flight plans retain their pins.
5. Rollback selects an earlier validated revision for future use. Retire
   through a recorded event. Upgrading AirStrike offers a comparison with
   new defaults. No automatic merge into a clone or replacement of an
   accepted plan is allowed.

Start with constrained templates and parsers where possible. Treat executable
extensions and Target code as untrusted. Run them in isolated workers with
bounded CPU, memory, time, output, filesystem, tools and network access.
Keep credentials, database access and the control service outside. If the
requested isolation cannot be provided, block that invocation. A privileged
operation goes through a narrow core interface with an independent grant check.

The least-privilege and downstream authorization rationale follows OWASP's
guidance on excessive agency at https://genai.owasp.org/llmrisk/llm062025-excessive-agency/
