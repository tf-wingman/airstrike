<h1 align="center"><img src="assets/airstrike-banner.svg" width="100%" alt="AirStrike — Agentic Testing Framework · Project Wingman / Agent Fleet"></h1>

<p align="center">
  <a href="examples/README.md"><img src="assets/buttons/run-demo.svg" alt="Run demo"></a>
  <a href="docs/definitions.md"><img src="assets/buttons/field-guide.svg" alt="Field guide"></a>
</p>

**AirStrike** is an **Agentic Testing Framework** built to break the cycle of
endless AI fixes and retests. Define what the software must do. Freeze a plan,
run it across dedicated hosts and trace every verdict back to its evidence.

The design goal is **millions of test cases simultaneously per project**,
reviewed through one matrix. [Current engine limits](backend/core/src/planner/limits.rs)

## Four passes. One blind spot.

A viewer tries to save a document. The app says `permission denied`.
Did the file change anyway?

[![Spec Matrix. The editor saves version 2. The viewer gets a refusal and still sees version 1. Four checks pass. No check identifies the editor in revision history.](assets/matrix.svg)](examples/document-checks.json)

In the [two-minute demo](examples/README.md), change one simulated response.
The refusal check stays green. The reopened file exposes the unauthorized
write. Replay the first run to see why it passed. No model account required.

## Flight plan

Run a whole **Target**, a named **Campaign** or the cases that fit one
**Host**. Follow a job down to its logs. Stop, resume, abort or retry it.

Use deterministic checks wherever they give the best evidence. Reserve an
Agent for high-impact judgments, like whether an AI answer faithfully
represents its sources. Replay uses the original observations and grades
without calling a model again.

**Connect** &nbsp; [HTTP](backend/workers/HTTP.md) · [Chromium](backend/workers/browser/README.md) · [SSH](backend/workers/SSH.md) · [Codex and OpenCode](backend/providers/README.md)<br>
**Operate** &nbsp; [Web](clients/web/) · [Desktop](clients/desktop/) · [TUI](clients/tui/) · [CLI](clients/rust-sdk/)<br>
**Explore** &nbsp; [Directives](DIRECTIVES/README.md) · [Program catalog](DIRECTIVES/PROGRAM_CATALOG.md) · [MIT license](LICENSE)

---

<a href="assets/airstrike.svg"><img align="right" src="assets/airstrike.png" width="64" height="64" alt="AirStrike insignia"></a>

AirStrike is part of **Project Wingman** · **Agent Fleet**<br>
https://github.com/tf-wingman

*For the glory of mankind.*
