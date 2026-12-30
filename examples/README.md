# A two-minute tour of AirStrike

Can a document change even after the app reports “permission denied”? This
tour checks the decision and the reopened document separately. The local
worker emits fixed sample receipts using `echo`. AirStrike plans, executes,
logs and evaluates the assertions. No document service or model is involved.

To try a compressed matrix, follow the [product walkthrough](../docs/matrix.md).
It adds document formats, edits one cell and compares two saved revisions.
Run one walkthrough at a time so the local Host is free.

For an AI product, try [the refund reply](refund-reply.md). Two fields
pass while the assistant promises a payout that nobody approved.

Use a running server with its default `local` binding free, the `airstrike`
CLI, Bash and `jq`. Set `AIRSTRIKE_TOKEN_FILE` to your administrator token
file. Run the blocks in order from the repository root in one terminal.

## Preview the whole Target

Create a fresh Target because import replaces the working definition.
`--keep-agents` preserves the initial Agent settings. The Host belongs
exclusively to this Target until you release it.

```bash
tour=$(mktemp -d)
airstrike create "Document checks" > "$tour/target.json"
target=$(jq -er .id "$tour/target.json")
airstrike import "$target" examples/document-checks.json --keep-agents \
  --revision "$(jq -er .revision "$tour/target.json")" \
  --reason "Load document sample" > "$tour/base.json"
airstrike preview "$target" | jq '.obligations[] | select(.disposition == "missing") | {behavior, config}'
```

Five promises apply across the two roles. Four have assertions. The editor's
revision history has no observer yet, so `attributed` appears as a gap.
Open **Document checks → Spec Matrices → Editing** in a client.

| Document role | Save changes | Reopen document | Read revision history |
| --- | :---: | :---: | :---: |
| Editor | ☑ | ☑ | ☑ |
| Viewer | ☑ | ☑ | — |

The viewer's tick under **Save changes** requires a refusal. The editor's
tick requires a successful save. Select either cell's details to compare
the rules and follow the link to the case that implements them. A refused
save creates no new revision, so the last viewer cell is inapplicable.

## Run the viewer Campaign on one Host

```bash
airstrike preview "$target" --campaign viewer --host local > "$tour/plan.json"
first=$(airstrike start "$target" --plan "$tour/plan.json" | jq -er .id)
airstrike run "$target" "$first" --check > "$tour/pass.json"
jq '.assessment | {verdict, counts}' "$tour/pass.json"
```

The viewer job takes about four seconds. Both assertions should be green
in **Execution**. The editor row stays outside this Campaign.
The save was refused for the expected reason and reopening returned
`document v1`. In the client, open the job and inspect the two step logs.

## Change one receipt and run again

Simulate an unauthorized write. Leave the denial receipt and the expected
document untouched. Only the viewer's second observation changes.

```bash
jq '.definition | (.cases[] | select(.key == "viewer-save") |
    .steps[] | select(.key == "reopen") | .task.text) = "document v2"' \
  "$tour/base.json" > "$tour/changed.json"
airstrike import "$target" "$tour/changed.json" \
  --revision "$(jq -er .target.revision "$tour/base.json")" \
  --reason "Simulate a write after refusal" > "$tour/second.json"
airstrike preview "$target" --campaign viewer --host local > "$tour/plan.json"
second=$(airstrike start "$target" --plan "$tour/plan.json" | jq -er .id)
airstrike run "$target" "$second" --wait | jq '.assessment.checks[] | {behavior, verdict, actual}'
airstrike replay "$target" "$first" | jq '{verdict, counts}'
```

The second run shows a green refusal and a red preservation assertion. Replay
recomputes the first run from its original evidence. Both original assertions
still pass, and replay starts no jobs.

## Release the Host

Restore the example and clear its binding so another Target can use
`local`. Both runs remain available. These commands use the revision
captured above so an intervening edit will cause a conflict.

```bash
jq '.definition | .hosts[0].binding = ""' "$tour/base.json" |
  airstrike import "$target" - --revision "$(jq -er .target.revision "$tour/second.json")" \
    --reason "Restore sample and release the Host" | jq '.target.revision'
```
