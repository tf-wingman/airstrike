# Agent Workflow

## Confirmed behavior

Rename **Plan → Workflow** to **Plan → Agent Workflow**. Use **Agent Workflow** for the navigation item, page heading and links to this page.

Users can see what agents are working on, track progress and control each stage.

| Agent stage | What agents do |
| --- | --- |
| Product discovery | Analyze the product and record findings in [Product Knowledge](product-knowledge.md). |
| Existing test inspection | Identify existing tests, methods and coverage. |
| Test planning | Select behaviors to verify, testing methods and a budget. |
| Test design | Describe cases, variants and end-to-end procedures. |
| Test implementation | Write executable tests. |
| Test maintenance | Review run results and propose changes to tests. |

Test execution belongs to **Runs**. A user or a cron schedule starts a run. The Test Executor runs the tests. Agents use the resulting report for maintenance.

See [Workflow and handoffs](../SPECS/workflow.md) and [User workspace](../SPECS/workspace.md).
