# User workspace and Coordinator

## Navigation

Keep the product and target revision visible. Separate planning, design and evidence. Each item has one detail view. Links from another view open that same item at the referenced revision.

| Section | Main question | Views |
| --- | --- | --- |
| Plan | What needs testing and why? | Product assessment, inventories, scope, exclusions, budget and unresolved questions |
| Suites | What should each test verify? | Suite list by user task, case descriptions, variants, review changes and implementation links |
| Runs | What should run and what happened? | Run now, schedules, progress, reports, attempts, checks and links to external logs |

Keep application settings separate from these sections. A suite list counts cases. A run counts executions and attempts. Explain both counts at the point of use.

## My Profile

Open **My Profile → Workflow** from the user menu. Show one row per agent stage. Save these preferences per user in PostgreSQL.

| Stage | Initial choice |
| --- | --- |
| Understand the product | Automatic |
| Inspect existing tests | Automatic |
| Decide scope and methods | Automatic |
| Describe cases | Automatic |
| Implement tests | Automatic |
| Analyze results and propose maintenance | Wait for me |

- **Automatic** starts the stage when its inputs are ready within the user's workflow.
- **Wait for me** shows the inputs and previous work. The user can request changes or select **Approve and start**. Only dependent work waits.

For example, set **Implement tests** to **Wait for me** to review the descriptions before a writer starts. This approval applies to the next stage only. Run controls and release acceptance remain separate.

## Runs and cron schedules

- **Run now** starts the selected tests against the specified target. Show the product, selection and target before the user starts.
- During a [campaign run](executor.md), show target, current work, progress, blocked cases and cleanup issues. Let the user pause new assignments, resume or stop. Offer retry for eligible work. Show earlier attempts beside the retry.
- **Schedules** lets the user create, edit, enable, pause or delete a cron schedule for this product. Show the selected tests, target, cron expression, time zone, enabled state and next run time.
- Store schedules in PostgreSQL. The backend starts a due run even when the page is closed. Use the same [execution and reporting](execution.md) process as a manual start.
- In the run history, show who started the run or which schedule triggered it. Link to the Markdown and HTML summaries and detailed reports. Pausing or deleting a schedule prevents future starts and preserves past reports.

## Layout

```text
Product · Target revision                              Coordinator
─────────────────────────────────────────────────────────────────────
Plan        │ Suite / Case                 Review status │ Context
Suites      │ Guarantee and scope                        │ Case · V2
Runs        │ Setup and input variants                   │
            │ Step     Action          Check             │ Conversation
            │ 1        Request rename  HTTP 403          │
            │ 2        Read again      Name unchanged    │
            │ Cleanup · Changes · Evidence               │ Message
```

- Use a left navigation area, a main work area and a collapsible right sidebar. Collapsing the sidebar returns its space to the work area. Preserve selection, conversation, unsent text and pending work.
- Keep the selected suite, case ID, revision and review state visible while inspecting a [case](cases.md). Show implementation and execution status separately. A passing run cannot change a review decision.
- Place expected and observed values together in the result detail. Show the first failure and later attempts. Open the precise evidence for that check.
- Use aligned columns, readable numbers, short labels and clear section headings. Keep context when scrolling a large table. On narrow screens, stack an action with its checks. Let the chat overlay the work area with a clear close control.
- Support keyboard navigation and visible focus. Return focus to the control that opened a panel. Identify unsaved, missing, unavailable and conflicting data with text.

## What the Coordinator can do

The Coordinator can explain information the user is allowed to see. Its **only write operations** are edits to the current product's suite definitions and test descriptions. This includes suite membership, case names, setup, inputs, variants, steps, checks and cleanup.

It cannot change settings, project permissions, scope policy, executable code, fixtures, parsers, templates, acceptance, run state, results, reports or logs. It cannot start a run, manage schedules, approve a stage, publish a change externally or grant itself an exception. These limits also apply to delegated actions and to text embedded in a case.

Use backend commands for all edits. The same field rules and revision checks apply to direct edits and chat edits. The Rust backend checks the user's rights and the Coordinator's narrower authority. Confirmation never expands that authority.

## Resolve what the user means

1. When the user sends a message, attach the product, page, selected object IDs, visible revision, active variant, relevant filters, focused field and draft state. Show a compact context label in chat.
2. Use this structured context first. For visual references, support a redacted image of the relevant app region when image input is available. Exclude credentials, unrelated windows and hidden data. An image can clarify a reference. Resolve every edit to a record ID.
3. If several targets fit, ask the user to identify the target. Never guess from a row number. If the user sorts or navigates, retain the original target. Refuse a cross-product write.
4. Apply a clear, reversible edit directly to a draft. For an otherwise permitted destructive, external or costly effect, show its scope and request confirmation first. Refuse any effect outside the allowed operations.
5. If the record or unsaved field changed, preserve the newer content and show the conflict. Do not overwrite it. A repeated request with the same identity must not apply the edit twice.
6. After the backend confirms the save, show the changed fields, previous and new values, revision and link. If the save fails, identify what remains unsaved.

## Acceptance examples

- The user selects V2 and asks to change “this expected reply.” Sorting the table cannot redirect the edit to V1.
- Editing an accepted case creates a draft. The previous acceptance and reports stay attached to their original revision.
- A request to change a setting, modify test code, accept a case or rewrite a failure changes nothing. The Coordinator can explain the applicable restriction.
- Closing and reopening the sidebar preserves the conversation and its product context. Switching products cannot expose another product's chat or records.
