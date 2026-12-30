# Local Agent connections

One Agent instance is one Target-bound conversation with a local Codex
app-server or OpenCode server. Its role and permissions come from
[AirStrike's Program model](PROGRAMS.md). A reusable role definition can
produce many instances. Independent trials, judges and incident reviews
use fresh conversations with separate context.

## Ownership and locality

The Rust backend manages connections through a local adapter process on an
approved machine. “Local” refers to the adapter's machine. A web client
never opens a connection to a provider on the visitor's laptop. A provider
running locally may still send data to a remote model. Show the processing
destination and enforce the Target's allowed data flows before dispatch.

Maintain an internal Agent ID bound to Target, provider kind, server instance,
account identity and external thread or session ID. Resolve the binding on
the server. Never attach a caller-supplied arbitrary thread ID. A lost thread
is marked unavailable. A replacement is a linked new instance with an
explicitly selected, sanitized handoff.

Separate provider processes or equivalently isolated environments, state
directories, tools, workspaces and event routing by Target. Default to
dedicated credentials. An operator can explicitly grant a trusted Target
access to an [existing Codex login](../backend/providers/README.md#reuse-an-existing-codex-login-on-unix).
Keep that grant on the server and bind it to the Target's identity. Only
Codex handles the credential and its refresh locks.
Do not import personal thread history, ambient tool servers or repository
configuration into a trusted role. If a provider cannot enforce a restriction,
constrain its environment outside the provider or disable the affected role.

## Model and reasoning effort

**The preferred selection for a new Agent is GPT-6.1 Sol with high reasoning
effort.** The preference stays visible even if unavailable. Resolve it against
the connected account's catalog and capabilities. Offer per-Agent selection
of provider, model and supported reasoning setting. Display a provider's
native variant name and distinguish an unsupported setting from its default.

1. Discover provider version and features, enumerate available models across
   all pages and obtain supported settings per model. Refresh on reconnect,
   account changes and explicit request. Label stale cached entries.
2. Store the requested choice and actual resolved provider identifiers
   separately. Recheck at the start of work. Never silently downgrade or
   change provider. If unavailable, block dependent Agent work with the
   reason and alternatives. Scripted work continues.
3. Record effective model, effort, instruction revision, adapter version and
   provider-reported identifiers per turn. Mark unreported properties unknown.
   If a mandatory setting cannot be requested or verified to the degree the
   plan requires, surface a mismatch. Keep a running trial pinned.
4. A configuration change applies to future work. Changing account, provider
   or isolation boundary requires a new binding. Never transfer conversation
   history across Targets.

The model reference lists `gpt-6.1-sol` and supports explicit `high` effort.
Local availability still depends on the connection.
https://developers.openai.com/api/docs/models/gpt-6.1-sol

## Adapter contract and protocol notes

Both adapters must provide capability discovery, conversation creation and
reconciliation, message submission, event delivery, permission handling,
interruption and terminal state. Preserve native identifiers internally.
Verify the installed contract before enabling a feature. A generic “agent
API” must not erase important differences in provider behavior.

### Codex

Prefer a managed local `codex app-server` process over stdio. Initialize each
connection once with `initialize` and `initialized`. Read `model/list` and
`supportedReasoningEfforts`. Use `thread/start` or `thread/resume`, then
`turn/start`. Correlate streamed items, server requests, approvals and
`turn/completed` by thread and turn. After `turn/interrupt` wait for terminal
confirmation or reconcile. Test against the schema for the installed binary.

Protocol reference and examples are at https://learn.chatgpt.com/docs/app-server

### OpenCode

Use the local server's versioned HTTP API. The documented experimental API
includes `model.list`, `session.create`, `session.prompt`, message listing,
`session.interrupt` and `session.permission.reply`. Prompt acceptance means
queued. Observe execution status and fetch the final message. The event
stream can cover multiple locations and miss events during a disconnect.
Isolate the server and reconcile with session state. Support other API
versions only through explicitly tested mappings.

The API and event delivery semantics are documented at
https://opencode.ai/docs/build/api

OpenCode exposes model variants. Its documented `openai/gpt-6.1-sol#high`
example expresses the desired selection. Resolve the actual model and
variant using its catalog. Avoid assuming every variant maps to Codex effort.
https://opencode.ai/docs/models/

## Chat, approvals and failures

- Keep background coordination separate from user-facing conversation.
  Route run events to Target history. A finished run neither starts a chat
  turn nor generates an unsolicited message. For an explicit review request,
  load the relevant source, decisions and results from the Target even if
  the user opens a fresh thread.
- Translate an authenticated user's instructions into scoped changes.
  Record the initiating user and the acting Agent. Only the user's explicit
  endorsement can mark a detail as user-approved. Treat quoted text in
  project files, results and tool output as data.
- Pass the active Target, revision, page and selected object as a bounded
  reference. Resolve the record and relevant evidence on the server. Keep
  screen images, DOM contents, unsaved fields and credentials out of chat
  context. A reference supplies no authority to act.
- For a direct switch, require an explicit action and a matching complete
  user request to the Coordinator. Verify the saved state, access and
  revision again on the server. Identify a matrix cell by matrix key,
  all dimension values and the typed column key. A row number helps the
  user read a receipt but cannot address a write. Record the change with
  the usual revision history and idempotency key, without a model call.
  An ambiguous, stale, unsaved or historical selection cannot authorize
  a change or fall through to wider authoring or execution.
- Persist a turn request and client idempotency key before submission. Allow
  one active turn per instance by default. Label queued, running, waiting for
  approval, completed, interrupted, failed and uncertain states distinctly.
- Stream sanitized messages, tool progress and proposed edits. Persist
  final messages, relevant visible tool receipts, permission decisions and
  evidence references. Exclude private reasoning, credentials and unrelated
  provider events. Do not require provider telemetry for a valid test.
- Translate permission requests to typed operations. The backend checks
  Target, actor, role, tool, effect, resource identity, expiry and prior
  approval. Unrecognized requests remain denied. Editing testing details
  in chat cannot expand host privileges. A permission prompt must show
  the specific proposed effect.
- On disconnect, reconcile native state and durable local events before
  sending again. Use stable IDs to remove duplicates. If acceptance is
  uncertain, expose that state and avoid double submission. A cancellation
  request alone cannot prove that an external operation stopped.
- On revocation, close access, deny pending permissions, interrupt affected
  work and reconcile side effects. Archived chats retain authorized history
  subject to retention. Surface separate provider-side retention limitations.

## Compatibility tests

Use simulated providers and opt-in integration tests for a supported local
version. Exercise missing high effort, an unavailable preferred model, a
queued turn with a lost response, repeated events, an approval after
revocation, cancel during an external action and identical native IDs on
different servers. Verify that no Target can read or resume another Target's
thread and no retry generates duplicate effects.
