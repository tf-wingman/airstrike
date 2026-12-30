<h1 align="center"><img src="assets/airstrike-banner.svg" width="100%" alt="AirStrike — Agentic Testing Framework · Project Wingman / Agent Fleet"></h1>

<p align="center">
  <a href="docs/start.md"><img src="assets/buttons/get-started.svg" width="142" alt="Get started"></a>
  <a href="media/film/README.md#airstrike--concept-film"><img src="assets/buttons/watch-film.svg" width="142" alt="Watch the 36-second AirStrike film"></a>
  <a href="examples/README.md"><img src="assets/buttons/run-demo.svg" width="142" alt="Run demo"></a>
  <a href="docs/definitions.md"><img src="assets/buttons/field-guide.svg" width="142" alt="Field guide"></a>
</p>

**AirStrike** is an **Agentic Testing Framework** built to break the cycle of
endless AI fixes and retests. Define what the software must do. Freeze a plan,
run it across dedicated hosts and trace every verdict back to its evidence.

Our goal is **millions of test cases simultaneously per project**.
[Current limits and benchmarks](docs/scale.md)

## 4 passes. 1 blind spot.

A viewer gets `permission denied`. Did the document change anyway?

[![Spec Matrix. The editor saves version 2. The viewer gets a refusal and still sees version 1. Four assertions pass. No assertion verifies who made the edit.](assets/matrix.svg)](examples/document-checks.json)

The matrix shows both roles. [Run the viewer campaign](examples/README.md)
and change the second response to `document v2`. **Reopen** turns red while
**Save** stays green. The yellow cell marks a separate risk. No test checks
who made the edit.

For a larger grid, [write a Cartesian product](docs/matrix.md). Set one
default, tick individual exceptions and give each cell its own expected
behavior. An Agent can read just the changes between two revisions.

## Flight plan

Launch by **Target**, **Campaign** or **Host**. Inspect a job's logs as it
runs. Stop at a safe boundary, resume, abort or retry.

[![Agents write cases from the Spec Matrix. The Executor uses the inventory to schedule jobs on dedicated Hosts and records evidence for replay or review.](assets/flight-plan.svg)](DIRECTIVES/EXECUTION.md)

In the [AI support demo](examples/refund-reply.md), a chatbot returns the
right ticket and status, then promises a refund by Friday. Two scripted
assertions pass. [Ask a Judge](docs/agents.md#choose-when-a-model-should-run)
to catch the unsupported promise. **Replay** uses the recorded evidence
without another model call.

**Connect** &nbsp; [HTTP](backend/workers/HTTP.md) · [Chromium](backend/workers/browser/README.md) · [SSH](backend/workers/SSH.md) · [Codex and OpenCode](backend/providers/README.md)<br>
**Operate** &nbsp; [Web](clients/web/) · [Desktop](clients/desktop/) · [TUI](clients/tui/) · [CLI](clients/rust-sdk/)<br>
**Explore** &nbsp; [Directives](DIRECTIVES/README.md) · [Program catalog](DIRECTIVES/PROGRAM_CATALOG.md) · [Contribute](docs/contributing.md) · [MIT license](LICENSE)

<p align="center">
  <a href="media/film/README.md#airstrike--concept-film"><img src="assets/airstrike-poster.png" width="560" alt="Watch the AirStrike concept film · 36 seconds"></a><br>
  <a href="https://raw.githubusercontent.com/tf-wingman/airstrike/main/assets/airstrike.mp4"><strong>Download the film with sound</strong></a> · MP4 · 1080p · 6.6 MiB
</p>

---

<a href="assets/airstrike.svg"><img align="right" src="assets/airstrike.png" width="48" height="48" alt="AirStrike insignia"></a>

AirStrike is part of **Project Wingman** · **Agent Fleet**<br>
https://github.com/tf-wingman

*For the glory of mankind.*
