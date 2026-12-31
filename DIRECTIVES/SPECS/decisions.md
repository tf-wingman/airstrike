# Open decisions

The proposals below are for review. They give no runtime permission. Move an agreed choice into its owning specification and remove it here.

| Question | Suggested first choice | Why it matters |
| --- | --- | --- |
| Which product and operation should be the first pilot? | Pick a reproducible defect with a known fix. Start with the [native runner](execution.md) and result format the product already uses. | This determines which adapter to implement first. |
| How should the product team publish test changes? | Keep drafts local. Let the team select its review branch and publication rights. | Publication applies only to versioned test assets. |

## First evaluation

Choose one operation with a known defect, a corrected build and a native test. Hide the test during discovery. Have a second agent reconstruct the check from the case description. Verify the intended failure and the fix. Remove one prerequisite and verify the gap. Then reveal the upstream test to check reuse.

Use the [17-project evaluation](evaluation.md) to find gaps that justify additional questions, methods or adapters.
