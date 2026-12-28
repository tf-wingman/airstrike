# AirStrike

**“Just one more fix” is a holding pattern.**

AirStrike is an **Agentic Testing Framework** for teams building software with
AI agents. Decide what the software must do, freeze a test plan and launch it.
When a check fails, the evidence stays on record. The fix gets a new run.

Our mission is to run **millions of test cases simultaneously per project**
while keeping the results readable by one person. That scale is a design goal.
The current engine enforces [per-plan limits](backend/core/src/planner/limits.rs).

[Run the example](examples/README.md) · [Read the directives](DIRECTIVES/README.md) · [MIT license](LICENSE)

## Four passes. One blind spot.

A viewer tries to save a document. The app says `permission denied`.
Did the file change anyway?

The [sample project](examples/document-checks.json) uses fixed responses
to test two roles. The **Spec Matrix** shows what each action must prove.

| Action | Editor | Viewer |
| --- | --- | --- |
| Save | ✓ Accepted | ✓ Refused |
| Reopen | ✓ Version 2 | ✓ Version 1 |
| Read history | **Gap** · Who saved it? | — Outside scope |

The gap is visible before launch. All four checks can pass while the fifth
behavior, identifying the editor, remains untested.

In the [two-minute tour](examples/README.md), run the viewer Campaign twice.
Change one response to simulate a write after refusal. The refusal check
stays green. The check on the reopened file turns red. Replay the first run
to see why it passed. The tour uses one local Host and no model account.

## Flight plan

1. **Select a Target.** Each project has its own members, definitions, Agents
   and history. Its Resource Inventory can include several dedicated physical
   hosts or VMs, each with its own capabilities and limits.
2. **Choose the scope.** Run a whole Target, a named Campaign, or the cases
   that fit one Host. Preview the exact assignments, prerequisites and gaps.
   The Executor owns scheduling and resource allocation.
3. **Follow the evidence.** Open a matrix cell to inspect the case, steps,
   attempts and logs. Stop a job at a safe boundary, resume it, or abort it.
   Replay evaluates recorded observations without starting another job or
   calling a model.

## Rules of engagement

**Use deterministic checks wherever they give the best evidence.** A status
code, a saved value or a forbidden tool call can settle a question even when
the software under test uses AI. Reserve an Agent for high-impact judgments
such as whether a generated answer faithfully explains its sources.

**Keep authority explicit.** A Coordinator can help discover requirements,
write cases and launch work within the Target's grants. A Solver of Last
Resort can investigate a blocked job. Going beyond its recovery permissions
requires approval. Reports and reviews arrive in chat when you ask for them.

## Field manual

| Task | Guide |
| --- | --- |
| Test a service or a browser journey | [HTTP](backend/workers/HTTP.md) · [Chromium](backend/workers/browser/README.md) |
| Connect a remote Host | [SSH worker](backend/workers/SSH.md) |
| Configure an Agent | [Codex and OpenCode](backend/providers/README.md) · [Agent roles](DIRECTIVES/PROGRAM_CATALOG.md) |
| Inspect the engine | [Rust backend](backend/) · [Clients](clients/) · [API contracts](contracts/) · [PostgreSQL](backend/db/README.md) |

---

AirStrike is part of **Project Wingman** · **Agent Fleet**

https://github.com/tf-wingman

*For the glory of mankind.*
