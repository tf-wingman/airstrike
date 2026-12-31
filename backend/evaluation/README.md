# Compare three frozen plans

Use this developer tool after three independent assessments. Freeze each `scope/plan.json` before showing the evaluator any answers. Keep the cases at the same revisions for manual inspection.

From the repository root, run the following command with paths to the three files.

```sh
cargo run -q -p airstrike-evaluation -- A.json B.json C.json
```

The command reads local files up to 16 MiB each and writes JSON to standard output. It does not start an agent or a test. Keep output out of Git.

## Read the comparison

- Check the input revisions, catalog version and budget limits first. Also verify the target, permissions, prompts and model separately. A plan does not contain all those inputs.
- `same_inputs` compares the saved `inputs_sha256` values. It is null when either plan lacks a digest. The tool cannot verify the original files from the plans alone.
- Each plan lists missing required obligations, reasons, selected method counts and estimated cost. The tool calls the current selector twice with the saved proposals and gaps. Compare both replays with each other and with the saved plan.
- `selected_overlap` divides shared selected obligation IDs by distinct selected obligation IDs across both plans. The lowest score uses only pairs with evidence.
- `selected_operation_overlap` uses the same calculation for distinct, nonempty operation IDs. Both scores are null for an empty union. Two plans can select the same operation and check different actors, variants or outcomes.
- `operation_method_changes` shows different sets of selected `[method, implementation]` pairs for shared operations. Matching sets do not establish equal checks, timing or coverage.
- Inspect effect, method and boundary changes for all shared proposals, including omissions. Two values follow the order in the pair name. For AB, the first value belongs to A.

Matching IDs establish selection stability only. Inspect actual assertions, build identity and execution evidence separately. A zero exit code means the comparison ran. It gives no release approval.

## Compare a private reference list

Supply an optional fourth file after the three plan paths. Prepare this list independently. Keep it outside the assessed repositories and agent inputs.

```json
{
  "critical": [{
    "operation_id": "rename",
    "actor": "editor",
    "variant": "valid",
    "initial_state": "draft",
    "event": "save",
    "observation": "next read",
    "expected": "new name",
    "prohibited": "deleted"
  }],
  "unassessable": {"undo": "No contract for a rollback."}
}
```

The tool derives each ID from the first six fields with the planner's identity rule. It counts a match only when the plan selects that ID and both effect strings match exactly. Inspect each miss. A different label or phrasing can describe equivalent behavior. The tool lists unassessable items separately and excludes them from the count.
