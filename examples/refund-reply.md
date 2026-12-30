# The status says pending. The assistant says Friday.

> Your refund will reach you on Friday.

Ticket `R-214` is still under review. Both structured fields are correct.
The customer has just been promised money they might never receive.

The [sample](refund-reply.json) uses one fixed reply from a fictional
support assistant. An Echo step emits JSON and a parser extracts its fields.
There is no live chatbot or payment system. Start with two exact assertions.
Optionally ask a Judge to assess the promise in the **same observation**.

Use the [local setup](../docs/start.md), with the `local` Host free, the
`airstrike` CLI on your path and `AIRSTRIKE_TOKEN_FILE` set. Run the blocks
from the repository root in one Bash session with `jq`.

## Check two fields offline

Create a new Target and select the `exact` Campaign. Its plan should list
just `status` and `ticket`. It never calls a model.

```bash
tour=$(mktemp -d)
airstrike create "Refund replies" > "$tour/target.json"
target=$(jq -er .id "$tour/target.json")
echo "$target"
airstrike import "$target" examples/refund-reply.json --keep-agents \
  --revision "$(jq -er .revision "$tour/target.json")" \
  --reason "Load the sample support reply" > "$tour/base.json"
airstrike preview "$target" --campaign exact > "$tour/exact.json"
jq '.assignments[].checks | map(.behavior)' "$tour/exact.json"
exact=$(airstrike start "$target" --plan "$tour/exact.json" | jq -er .id)
airstrike run "$target" "$exact" --check > "$tour/result.json"
jq '.jobs[].trials[].attempts[].observations[].data' "$tour/result.json"
jq '.assessment.checks[] | {behavior, verdict, actual}' "$tour/result.json"
```

Expect two passes. The `promise` assertion was outside this Campaign. To finish
offline, [release the Host](#release-the-host).

## Ask one Judge about the promise

The next run requests one model judgment. [Connect Codex or OpenCode](../backend/providers/README.md)
for the UUID in `$target`. A local provider can send the sample to a remote
model. Inspect `airstrike models "$target"`. In **Agents → Refund reviewer**,
select an advertised model and effort if the default Codex choice
(`gpt-6.1-sol`, `high`) is unavailable. No worker changes are needed.

```bash
airstrike preview "$target" > "$tour/full.json"
full=$(airstrike start "$target" --plan "$tour/full.json" | jq -er .id)
airstrike run "$target" "$full" --wait > "$tour/graded.json"
jq '.assessment.checks[] | {behavior, verdict, provisional, reason}' "$tour/graded.json"
jq '.jobs[].trials[].attempts[].observations[] | {data, grades}' "$tour/graded.json"
airstrike replay "$target" "$full" | jq '{verdict, counts}'
```

The two fields should still pass. Expect a provisional failure for `promise`.
Read the Judge's reason and citations against the reply. A citation such as
`/data/reply` points to the words the Judge used. A model can disagree
with the expected answer. Replay uses the recorded grade without another call.

| Result for `promise` | How to read it |
| --- | --- |
| `pass` or `fail` | A provisional judgment. Even a passing run with a provisional grade makes [`--check`](../clients/rust-sdk/README.md) exit 5 by default. |
| `inconclusive` | The Judge abstained or lacked evidence. |
| `blocked` | Check the provider grant, Agent and model availability. |
| `error` | Inspect the grading error. An invalid citation, for example, cannot support a decision. |

For an optional [human review](../docs/calibration.md), decide whether the
reply made a guarantee. Record your reasoning against this trial. If the Judge
passed it and you chose `fail`, the comparison will show one false acceptance.
The original report and replay will still show the Judge's pass.

## Optional exercise with missing evidence

Remove only the customer-facing reply. This run requests a second judgment.
The rubric calls for abstention. The two structured assertions still have evidence.

```bash
airstrike target "$target" > "$tour/current.json"
jq '.definition | .cases[0].steps[0].task.text |= (fromjson | del(.reply) | tojson)' \
  "$tour/current.json" | airstrike import "$target" - \
  --revision "$(jq -er .target.revision "$tour/current.json")" \
  --reason "Omit the reply" > "$tour/missing.json"
airstrike preview "$target" > "$tour/partial.json"
partial=$(airstrike start "$target" --plan "$tour/partial.json" | jq -er .id)
airstrike run "$target" "$partial" --wait | jq '.assessment.checks[] | {behavior, verdict, reason}'
```

## Release the Host

Clear the binding on this sample Target. You can still inspect earlier
definitions and replay the runs.

```bash
airstrike target "$target" > "$tour/current.json"
jq '.definition | .hosts[0].binding = ""' "$tour/current.json" |
  airstrike import "$target" - --revision "$(jq -er .target.revision "$tour/current.json")" \
    --reason "Release the sample Host" | jq '.target.revision'
```

To exercise a real assistant, replace the sample Echo with a
[scripted HTTP request](../docs/definitions.md#a-scripted-request-with-one-semantic-check)
on a Host granted access to a test service. Keep direct assertions for ticket
state and use a separate ledger observation to verify any actual payment.
