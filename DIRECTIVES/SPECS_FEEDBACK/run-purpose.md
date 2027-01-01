# Run purpose and test selection

## Observed gap

The user cannot see which tests the plan assigns to a pull request, a merge, broader coverage or a release.

- **Plan → Scope & budget** shows a free-text purpose in each obligation's details.
- **Runs → New run** and **New schedule** list four purposes. The form does not explain them or show which cases match.
- Selecting **Pull request** leaves the test selection unchanged. The user must choose the cases and variants.

## Existing limits

A purpose explains why a test runs. A schedule sets when it runs. A manual check requires a person to act or judge the result. Only a user or a user-enabled schedule can start a run.

## Open decision

Should the app show the matching tests only, or also select them for review?

See [Run purpose](../SPECS/workflow.md#choose-the-purpose-of-a-run) and [Runs and cron schedules](../SPECS/workspace.md#runs-and-cron-schedules).
