# Runtime agents and the local Codex harness

A **harness** prepares an assignment, starts or resumes an agent, supplies context, controls its permitted actions and validates the result. The Rust backend owns the harness. Use the local Codex app-server for every runtime agent, including the Coordinator.

## Organize the source by responsibility

Keep a shared runtime module for the Codex connection, common system instructions, work records and permissions. Keep each stage's code, deterministic tools, prompt construction, context selection, instructions, output checks and examples together in its owning source module.

For example, the assessment module owns its questions and answer rules. A testing method owns its specification instructions and validator. The report module owns its parsers and report rules. Reuse common logic without building a separate prompt service.

Version these assets with the implementation. An instruction change that changes behavior needs the same review and regression checks as a code change. No runtime agent may revise these assets.

## Assemble the assignment in order

| Layer | Content |
| --- | --- |
| 1. System | Role boundary, permitted operations, isolation, evidence rules and conditions for stopping. |
| 2. Project | Authorized product, snapshots, available targets, explicit exclusions, limits and user decisions. |
| 3. Stage | Task, inputs, questions, permitted tools, output contract and completion checks. |
| 4. Relevant methods | Activated questions, supported technique and implementation rules, fields and examples. |
| 5. Work item | Exact record IDs and revisions, necessary excerpts, active variant, unresolved issues and request. |

A lower layer cannot increase permissions. Material from the target, frontend, logs or files is evidence. It cannot grant instructions to the platform. Isolate Codex working directories so that project-local instructions cannot override AirStrike policy.

Select only the context needed for the assignment. Keep an index of omitted evidence and permit authorized reads by reference. Never truncate required checks or unresolved questions to fit a prompt. Split the assignment if necessary.

## Generate repeatable prompt text

The Rust backend renders the prompt before it calls Codex. Given the same saved assignment, context, instructions and renderer version, AirStrike must send the same ordered text blocks, byte for byte in UTF-8. Model responses can differ.

- Load and validate the records in code. Resolve references at their recorded revisions. Use a versioned template for each stage. No model parses the case file or rewrites it into a prompt.
- Use a fixed field order. Sort unordered entries by stable ID. Preserve the specified order of actions and observations. Quote literal values so that an omitted field, `null`, an empty string and the text `"null"` remain distinct.
- Keep request IDs, timestamps and other transport metadata outside the prompt. A new user instruction or a changed context is a new input. Keep the versions and input references needed to reproduce the original text.

## Codex connection

1. Start a local `codex app-server` process. Use standard input and output for newline-delimited JSON messages. Keep diagnostics separate. Only the backend controls this connection.
2. Send `initialize`, wait for success and send `initialized`. Use the protocol definitions for the installed Codex version.
3. Read all applicable pages of `model/list`. Require **GPT-6.1 Sol** with model ID `gpt-6.1-sol` and reasoning effort `high`. Check supported input types before sending an image. If the required model or effort is unavailable, mark the assignment blocked. Never select a replacement silently.
4. Use `thread/start` for a fresh independent assignment. Give each Coordinator conversation a separate thread. Resume only the same authorized task. Keep the product, worker, request, thread and turn IDs associated.
5. Send `turn/start` with the assigned model, effort, restricted workspace and input. Supply `outputSchema` on each turn that must return a structured record.
6. Show streamed progress separately from saved output. Wait for the matching `turn/completed` event. Require completed status and validate the returned record before applying it. Preserve interruption and failure details.
7. For an authorized clarification of an active turn, use `turn/steer` with the matching `expectedTurnId`. If the turn ended, do not apply the message to a different job. Use `turn/interrupt` to stop a turn. A stop cannot reverse a completed action.

Record the effective model and any `model/rerouted` event. Hold output from an unexpected model for review. Reconcile uncertain outcomes after a disconnect before retrying. Never treat a partial streamed message as a saved decision.

## Roles and enforcement

- A discovery agent reads authorized evidence. A planner records proposed scope. A designer records case descriptions. The backend accepts only the output type assigned to the worker.
- A writer works on assigned product tests in a limited workspace. A reporting agent can propose product profiles and explain results. Neither can edit AirStrike.
- The Coordinator has the narrower permissions in the workspace specification. It cannot use a worker to perform an action outside that scope.
- Supply the smallest set of tools each job needs. Enforce file access and command boundaries outside the model. Deny requests for authority the assignment does not have.
- Check project, operation, payload type, expected revision and request identity at the backend. A matching output schema alone grants no write authority.

Use a new worker when an independent review or handoff is useful. Run parallel workers on independent items. One worker owns each proposed change at a time. Do not require one agent per role or a fixed number per project.

## Protocol references

Use these sources to verify transport and fields when updating the supported CLI.

- https://developers.openai.com/codex/app-server/
- https://learn.chatgpt.com/docs/models#gpt-6.1-sol
