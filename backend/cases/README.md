# Case descriptions

Use one [JSON case](schemas/case.json) per family in the product test repository.
The [rename example](src/rename.json) has one procedure, two variants and four checks.
For the viewer, a 403 response satisfies only `status`. A fresh read must also
return the same document ID and the original name.

## Read a revision

1. Parse with `Case::parse`. Keep the case revision separate from the schema version.
2. For rule references, first call `case.with_rule_values(read)` with a reader for the same snapshot.
   Use the returned copy for `case.resolve(variant_id)` on the review sheet or `case.resolve_all()` for a writer.
   Supply the original case too. It has the shared setup, method, fixture pins and cleanup.
3. Use the resolved steps in order. Keep the step and check IDs when you change the view.
   Return every ID in `unresolved` to the designer. Leave those checks unverified.

## Supply an expectation

Use `check.expected` for a shared expectation or `variant.expected[check_id]` for a
row-specific expectation. Supplying both is an error.

| JSON value | Meaning |
| --- | --- |
| Field omitted in both places | Expectation missing |
| `null`, `""`, `"null"` | Three distinct literal values |
| `{"$input":"name"}` | The selected variant's named input |
| `{"$output":"target.key"}` | A value captured by an earlier step |
| `{"$rule":"policy"}` | A rule with a version in `case.rules` |

An input value stays literal. Only a top-level expectation can be a reference.
An output or rule stays symbolic until the consumer has independent evidence.
Never credit a symbolic reference as a matching literal.

Store fixtures in `fixtures/<id>.json` and rules in `fixtures/rules/<id>.json`.
Each JSON object must have strings `id` and `version` that match the key and value in the case's `fixtures` or `rules` map.
A referenced rule supplies one literal, for example `{"id":"policy","version":"2","expected":403}`.
The reader must return that exact version. A rule cannot delegate to another reference or run code.

Use `eq`, `ne`, `gt`, `ge`, `lt`, `le`, `contains` or `matches`.
Numeric tolerances apply to `eq` and `ne`. For `manual` or `judgment`, set `manual_by`.

## Validate the handoff

| Mode | What success permits |
| --- | --- |
| `Draft` | Save the structure with valid IDs, versions and local references. |
| `Implement` | Write code for complete checks. The assignment can still have gaps. |
| `Accept` | Submit this revision for user acceptance. Every variant must have a required behavior check. |

Use `case.diagnostics()` to display the gaps. The backend checks referenced assets
and records the user's decision separately. This crate does no I/O.

## Reuse cases

A [suite](schemas/suite.json) groups cases by task. Use `suite.validate_cases` with
one snapshot. A case can appear in more than one suite.

A [procedure](schemas/procedure.json) selects steps at pinned case revisions.
Pass those revisions to `procedure.resolve`. Each action includes only the
selected step's checks. The preceding state must match the next starting state.

A binding such as `{"document":"1.key"}` uses a capture from procedure step 1.
It applies to later uses of the same input in the same case revision and variant.
Selecting a cleanup step ends the shared fixture and its bindings. Always specify
final cleanup for the journey.

The designer reviews complete cases in batches. With several batches and
spare turns, it uses a short index of case titles to find tasks that cross
batches. A separate reviewer receives two to four complete records for each
candidate. It can decline the link. AirStrike validates the selected actions,
state changes and bindings before saving any procedure. Review is bounded by
the index page size and the remaining turns. It can miss a valid connection.

## Run a procedure

`procedure.execution_case` builds one temporary workflow with the procedure revision
and the variant `default`. Reserve the ID prefix `journey.` for these workflows.
Use the one-based position for each step. Step 2 has check `2.status` and
can read the capture `1.key`. The `journey` input keeps the original state
transitions and source pins. Each `journey_sources` entry gives the writer that
source's setup and exclusions. Another source can check what this one excludes.

Keep the procedure as the only stored description. A journey result covers only
its selected steps. It gives no source case a pass or release approval.
