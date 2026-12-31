# Open decisions

The proposals below are for review. They give no runtime permission. Move an agreed choice into its owning specification and remove it here.

| Question | Suggested first choice | Why it matters |
| --- | --- | --- |
| Which exact GPT-6.1 model ID should the installation request? | Use `gpt-6.1-sol` if the user confirms it and the local app-server offers High. | The version and effort are fixed. Pinning the ID prevents a different model from changing a comparison. |
| How should the product team store a case description? | Use a versioned JSON record with schema validation. Keep the [review sheet](cases.md) as the human view. | One loader can validate references and generate the same writer input. Prefer a different syntax only if editing the files directly is important. |
| Which runner and result format should come first? | Choose one native runner from the first pilot. Start with its machine-readable output. | Prove that a writer can collect, run and trace a real check before adding adapters. |
| Which database and permissions should AirStrike use? | Give the backend a dedicated database role. Reserve the supplied administrator for setup. Confirm the database name and grants before installation. | The connection address is known. The runtime privileges are open. |
| How should the product team publish test changes and raw evidence? | Keep drafts local. Let the product team select the review branch, evidence paths, publication rights and retention period. | Large traces and frequent logs affect repository size. The product's external repository owns the raw files in every case. |

## First evaluation

Choose one operation with a known defect, a corrected build and a native test. Hide the test during discovery. Have a second agent reconstruct the check from the case description. Verify the intended failure and the fix. Remove one prerequisite and verify the gap. Then reveal the upstream test to check reuse.

Use the [17-project evaluation](evaluation.md) to find gaps that justify additional questions, methods or adapters.
