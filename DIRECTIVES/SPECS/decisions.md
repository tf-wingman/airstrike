# Open decisions

The proposals below are for review. They give no runtime permission. Move an agreed choice into its owning specification and remove it here.

| Question | Suggested first choice | Why it matters |
| --- | --- | --- |
| How should the product team store a case family? | Try one versioned JSON record per family. See the proposal below. | The user and the writer need the same inputs, actions and checks for each variant. |
| Which runner and result format should come first? | Choose one native runner from the first pilot. Start with its machine-readable output. | Prove that a writer can collect, run and trace a real check before adding adapters. |
| Which database and permissions should AirStrike use? | Give the backend a dedicated database role. Reserve the supplied administrator for setup. Confirm the database name and grants before installation. | The connection address is known. The runtime privileges are open. |
| How should the product team publish test changes and raw evidence? | Keep drafts local. Let the product team select the review branch, evidence paths, publication rights and retention period. | Large traces and frequent logs affect repository size. The product's external repository owns the raw files in every case. |

## Proposal for review · One record per case family

Group variants that share a procedure. Store the common setup, actions, checks and cleanup once. Give each variant a stable ID, named inputs and expected values. Keep the schema version separate from the revision of the family.

Each family can have its own dimensions. A row identifies one concrete combination. Keep only the planned rows. Keep the supported values, constraints and coverage rule so the reviewer can see what was omitted. Pairwise selection can suggest rows when useful. It cannot supply expected results.

1. Rust reads the record. Reject duplicate keys and unknown schema versions. Validate the structure with JSON Schema. Check references, allowed combinations and required expectations separately.
2. Resolve shared values once for each variant. Identify it by family ID, revision and variant ID. Keep each step and check ID. Return the same resolved data to the [review sheet](cases.md) and writer.
3. React shows a list, table or two dimensions with filters. A grouped cell shows the number of variants. Open one before editing. A blank cell cannot establish that a combination is impossible.
4. Where the runner supports parameters, the writer implements the shared procedure once. Supply the resolved rows as test data. Compare the required variant and check IDs with collected tests and recorded observations. A missing check leaves a gap.

### Example · Update a project key

Use three dimensions for this illustration. Choose the actor, initial limit and request field. The table shows one actor who can edit the key. Each cell gives the variant ID, expected reply and saved value after a fresh read.

| Initial limit | Omit the field | Send explicit `null` |
| --- | --- | --- |
| 1 per 60 seconds | V1 · 200 · 1 per 60 seconds | V2 · 200 · Both fields cleared |

If the columns change to show the actor, both variants occupy one cell. Show **2 variants**. Never collapse them to one HTTP 200. Store omission and explicit null as distinct choices. The Sentry example in [Evaluate AirStrike](evaluation.md) supplies these two outcomes.

**Acceptance check.** Swap axes, sort the rows and filter to V2. Open V2 and compare its complete inputs, actions and checks with the writer's data for the same revision. Clear the filter and verify that V1 and V2 both remain. Then remove the saved-value assertion from a test. The system must report the missing evidence even if the HTTP check passes.

## First evaluation

Choose one operation with a known defect, a corrected build and a native test. Hide the test during discovery. Have a second agent reconstruct the check from the case description. Verify the intended failure and the fix. Remove one prerequisite and verify the gap. Then reveal the upstream test to check reuse.

Use the [17-project evaluation](evaluation.md) to find gaps that justify additional questions, methods or adapters.
