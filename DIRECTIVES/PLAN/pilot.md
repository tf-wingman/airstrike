# First pilot

Build and verify AirStrike first. After implementation, use AirStrike to assess the pilot product, write its tests and run a campaign. Keep these paths out of runtime defaults and prompts for other products.

Paths are relative to the AirStrike repository root.

| Path | Purpose |
| --- | --- |
| `../lurker` | Product to assess and test. Keep the source read-only. |
| `../lurker-test-suites` | Separate Git repository and local workspace for the pilot. |

Commit the product analysis, specifications, cases, test and support code, fixtures and reusable templates to the test repository. Keep logs and results, including generated summaries and reports, in its Git-ignored output directory. Follow the [storage specification](../SPECS/storage.md).
