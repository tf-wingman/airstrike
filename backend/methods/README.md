# Method catalogs

Use `catalog()` for review and the typed entries for an assignment. The versioned [questions](src/questions.json), [testing methods](src/methods.json) and [implementations](src/implementations.json) ship with the backend. A change to an ID's meaning requires a new version.

1. Use `implementations_for` with the required observations. No match means a missing capability. Check host availability separately.
2. Use `validate` for each method and parameter combination. Check the stored versions against `VERSION`.
3. Use `validate_variants` on the family. For a decision table, supply resolved effects. Declare required condition rows in `parameters.rows` to detect omissions. Omitted inputs and explicit null differ.

## Pairwise coverage

A case family can use these parameters.

```json
{
  "factors": {"format": ["text", "binary"], "mode": ["read", "edit"]},
  "constraints": [{"format": "binary", "mode": "edit"}],
  "required": [{"format": "text", "mode": "edit"}],
  "selection": "pairwise"
}
```

Here the interface has no binary edit operation. Three feasible pairs remain. If the interface can accept the request and refuse it, remove the constraint and test the refusal.

`pairwise_selection` preserves required rows and suggests further inputs within the row budget. A budget of two leaves one pair missing. Use `"selection": "sample"` to acknowledge partial coverage. Supply expectations for each row separately.

`pairwise_coverage` takes arrays of planned and observed input objects. It derives feasible pairs from all factors and constraints. A pair must occur in at least one possible complete row. A retry cannot increase the count for a repeated pair.

The search accepts up to 32 factors, 4,096 candidate pairs, 256 exclusions and 8,192 rows per input set. Factor names and string levels have a 128-byte limit. If a size or search limit applies, record the gap and split the family by behavior.

## Property trials

In addition to the property assertion, record a bound observation such as `{"generator":"bounded_int","actual":100,"replay":"seed 10"}`. Use the checked trial count from that attempt. `property_coverage` reports an unknown count for missing or mismatched generator evidence. A complete count with replay information establishes the work performed. The separate property assertion determines whether the rule held.
