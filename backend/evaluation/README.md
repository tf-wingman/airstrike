# Compare three frozen plans

Use this developer tool after three independent assessments. Freeze each `scope/plan.json` before showing the evaluator any answers. Keep the cases at the same revisions for manual inspection.

From the repository root, run the following command with paths to the three files.

```sh
cargo run -q -p airstrike-evaluation -- A.json B.json C.json
```

The command reads local files up to 16 MiB each and writes JSON to standard output. It does not start an agent or a test. Keep output out of Git.

## Read the comparison

- Check the input revisions, catalog version and budget limits first. Also verify the target, permissions, prompts and model separately. A plan does not contain all those inputs.
- Each plan lists missing required obligations, reasons, selected method counts and estimated cost. The tool calls the current selector twice with the saved proposals and gaps. Compare both replays with each other and with the saved plan.
- Each pair shows the count of shared selected IDs divided by the count of distinct selected IDs. Empty pairs have a null score. The lowest score uses only pairs with evidence.
- Inspect effect, method and boundary changes for all shared proposals, including omissions. Two values follow the order in the pair name. For AB, the first value belongs to A.

Matching IDs establish selection stability only. Inspect actual assertions, build identity and execution evidence separately. A zero exit code means the comparison ran. It gives no release approval.
