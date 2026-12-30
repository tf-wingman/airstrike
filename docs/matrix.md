# One matrix, many configurations

A Spec Matrix tells a case author which conditions matter and what the product
should do. Write the parameters once. Put operations across the top. Each
intersection answers two independent questions.

1. Should we test this operation here?
2. What would count as the right outcome?

The [working document example](../examples/product-matrix.json) has one Host,
two roles and two formats. The grid below shows all four configurations.
The column headings are operations. The text in a ticked cell describes the
expected behavior.

| Host | Role | Format | Open | Save | Export |
| --- | --- | --- | --- | --- | --- |
| local | editor | text | ☑ Show document | ☑ Save changes | ☐ |
| local | viewer | text | ☑ Show document | ☑ Refuse edits | ☐ |
| local | editor | pdf | ☑ Show document | ☐ | ☐ |
| local | viewer | pdf | ☑ Show document | — | ☐ |

These twelve cells request six checks. Three reusable cases implement them.
An unticked box means someone deliberately left the cell out. A dash means
the operation does not apply. An undecided cell awaits a decision. Passing
and failing belong to a specific run and never change these choices.

## Try it locally

Use a running AirStrike server, a configured CLI, Bash and `jq`. Start at
the repository root with the server's `local` binding available. The sample
uses fixed Echo receipts. It makes no model calls and needs no document service.
Use a fresh Target because import replaces its working definition.

```bash
work=$(mktemp -d)
airstrike create "Document matrix" > "$work/target.json"
target=$(jq -er .id "$work/target.json")
airstrike import "$target" examples/product-matrix.json --keep-agents \
  --revision "$(jq -er .revision "$work/target.json")" \
  --reason "Load the product example" > "$work/base.json"
rev=$(jq -er .target.revision "$work/base.json")
airstrike matrix "$target" page documents --revision "$rev" \
  --when role=viewer --column action:save | jq '{matrix_totals, totals, rows}'
airstrike preview "$target" --matrix documents > "$work/plan.json"
run=$(airstrike start "$target" --plan "$work/plan.json" | jq -er .id)
airstrike run "$target" "$run" --check | jq '.assessment | {verdict, counts}'
```

The filtered page shows one required refusal and one inapplicable operation.
The full matrix still requires six checks. In **Spec Matrices**, open the Save
cell for the viewer editing text. Change the expected behavior to see how
the editor clears the old assertion. Link an appropriate assertion before
saving or leave an explicit gap for a case author. Discard the draft before
continuing the CLI example.

```bash
airstrike matrix "$target" untick documents --revision "$rev" \
  --when host=local --when role=viewer --when format=text --column action:save \
  --reason "Defer the viewer refusal" > "$work/change.json"
next=$(airstrike matrix "$target" | jq -er .revision)
airstrike matrix "$target" diff --from "$rev" --to "$next"
airstrike matrix "$target" show documents --run "$run" | jq '.matrix.product'
```

The difference is one decision. The viewer's expectation survives the untick.
The frozen run still includes the original requirement. To finish, restore
the example and release its Host so another Target can use the binding.

```bash
jq '.definition | .hosts[0].binding = ""' "$work/base.json" |
  airstrike import "$target" - --revision "$next" --reason "Release the sample Host" > /dev/null
```

## Write a compact matrix

The `product` field means the Cartesian product of the chosen parameter values.
Four lists of 100 values describe 100 million configurations. A reader can
look up one cell directly. No pairwise sampling or spreadsheet export is needed.

Here is the matrix object from the example with the same decisions in a compact
layout. Declare the referenced dimensions, operations, behaviors and cases in
the [Target definition](definitions.md#spec-matrices).

```json
{
  "key": "documents",
  "name": "Document permissions",
  "dimensions": ["host", "role", "format"],
  "columns": ["action:open", "action:save", "action:export"],
  "product": {
    "default": "required",
    "columns": {
      "action:open": { "expected": { "text": "Show the document", "behaviors": ["opened"] } },
      "action:export": { "intent": "off" }
    },
    "overrides": [
      {
        "config": { "host": "local", "role": "viewer", "format": "text" },
        "cells": {
          "action:save": {
            "expected": { "text": "Refuse edits to a shared file", "behaviors": ["refused"] }
          }
        }
      },
      {
        "config": { "host": "local", "role": "viewer", "format": "pdf" },
        "cells": { "action:save": { "intent": "not_applicable" } }
      },
      {
        "config": { "host": "local", "role": "editor", "format": "pdf" },
        "cells": { "action:save": { "intent": "off" } }
      }
    ]
  }
}
```

| Question | Resolution order |
| --- | --- |
| Does this row exist? | Start with the chosen values, keep the union of supported profiles, remove invalid combinations. |
| Is this cell required? | Specific cell intent, then column intent, then product default. Only `required` requests work. |
| What should happen? | Specific cell expectation, then column expectation, then shared behavior rules. An expectation replaces the whole inherited expectation. |
| Can it pass? | An applicable assertion needs an implementing case and evidence from the run. Free text alone remains an `unspecified` gap. |

Use `undecided`, `off`, `required` or `not_applicable` for a product decision.
Use `off` for sparse opt-in coverage and `required` for broad coverage with
a few holes. A product follows changes to its parameter domains. Set a
matrix's `values` to pin local subsets. Review a domain expansion before
launching, especially with required defaults.

An override identifies all dimensions by key and value. Group changes to
several columns of one coordinate under the same `cells` object. Neither
a visual row number nor a page offset is a stable address. Repeating a
coordinate or giving a value outside the supported domain is an error.
Remove or move any affected exceptions when narrowing a domain.

Use a list of `variants` instead for a handpicked set of rows. A matrix
cannot contain both a product and a nonempty row list. Handpicked rows use
shared behavior rules. Convert to all combinations before attaching local
expectations. Review the new rows in the preview.

Open the saved table in **Specification → Use all combinations**. Choose
the default for new configurations. Existing cells keep all four states,
including undecided and inapplicable. A default that matches most existing
cells needs fewer exceptions. Review the number of added rows and required
cells before saving. If a previously picked row is now invalid, resolve the
affected row before converting. Cancelling leaves the picked table intact.

## Read and change one cell

The [Rust model](../contracts/src/definition/product.rs) and
[page reader](../contracts/src/definition/pages.rs) handle resolution. The
[edit service](../backend/core/src/matrix.rs) validates a batch against one
Target revision. Call these HTTP endpoints with POST under
`/api/v1/targets/{target}/matrix/`.

| Endpoint | Request | Result |
| --- | --- | --- |
| `page` | `revision`, `matrix`, zero-based `offset`, `limit`, optional `when`, `columns`, `focus` | A page of coordinates and effective cells. A complete `focus` selects its containing page. |
| `preview` | Candidate `definition` and page request in `query` | The same view after validating the draft, without saving. |
| `generate` | `revision`, `matrix`, `default` | A proposed product for a saved handpicked table, with counts and added rows. Review it before saving the definition. |
| `cases` | `revision`, `offset`, optional `matrix` or `case` | Reusable case links across the product. A coordinate appears only for a unique match. |
| `cells` | `revision`, `reason` and `edits` | One atomic change to the working definition. |

A cell edit can change the intent, the expectation or both. Send the reviewed
intent in `from` (`null` for undecided). Leave a property out to keep it.
Use `reset_expected: true` to inherit the column or shared expectation again.
The following request deliberately leaves the new requirement awaiting an
assertion.

```json
{
  "revision": 2,
  "reason": "Specify what a refusal must preserve",
  "edits": [{
    "matrix": "documents",
    "config": { "host": "local", "role": "viewer", "format": "text" },
    "column": "action:save",
    "from": "required",
    "expected": { "text": "Refuse edits and leave the document unchanged" }
  }]
}
```

Refresh on a revision conflict. Re-read the affected cells before retrying.
The edit writer removes differences that have returned to inherited values.
Resetting the final difference drops the whole override row.

## Hand changes to a case author

1. A Specification Agent inspects the Target and writes the domain, shared
   behaviors and exceptions. Review the saved grid at a particular revision.
2. A user or Agent edits a coordinate. The CLI diff reports a changed
   default once, or one local change with its before and after values.
   Read subsequent pages using `next_offset`. A domain change can affect
   many rows without listing every inherited difference.
3. In the Target's chat, ask the case author, for example,
   `/edit --since 2 Update the viewer refusal test and link its assertions.`
   Use `/review --since 2` with a request for read-only analysis.
   For a longer change set, continue with `--offset N` after `--since 2`.
   Check the revision and the edits before starting a new run.
4. The next plan resolves the current requirements. A prior run keeps its
   definition, selected expectations, checks and receipts. Editing coverage
   does not launch tests or spend model tokens on its own.

See [capacity and slicing](scale.md#plan-a-large-suite) for the difference
between viewing a large product and accepting a bounded run.
