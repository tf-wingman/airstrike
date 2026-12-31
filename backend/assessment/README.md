# Product assessment

AirStrike makes two independent passes over a fixed product revision. Neither pass reads an earlier plan. Each stage proposes versioned files for the product test repository.

| Pass | File | Contents |
| --- | --- | --- |
| Understand | `inventories/software.json` | Candidate entry points, aliases, callers, helper symbols, file locations and omissions |
| Understand | `analysis/assessment.json` | User tasks, effects, risks, relevant configurations, answers and open questions |
| Inspect | `inventories/existing.json` | Upstream test IDs, suite boundaries, checks, fixtures, limitations and references to other suites |

## Read the evidence

- Understand uses a blind scan even when the user permits Inspect. Source behavior is a claim about the selected code. It does not establish the intended behavior or prove that a build ran.
- A source reference gives a repository path and a one-based line number. `input:2` means the second declared product input. `notes:1` refers to the operator's instructions. `targets:1` describes the available hosts.
- An operation links related surfaces through `surface_ids`. The primary surface supplies its stable ID. A task found outside the static scan uses its entry point and evidence path. A repeated assessment may group tasks differently.
- Each answer identifies its subject and catalog question. An unknown answer records an examined question with insufficient evidence. An unexamined question remains a gap. Conflicting effects require review before case design.
- If two workers answer the same question, the review shows their combined evidence. The optional `citation_groups` keep each worker's sources together. The designer and writer can follow a shared area reference only within a group that cites the assigned task's source.
- Inspect distinguishes withheld access, unavailable source and inspected source. A companion reference does not grant access. Each suite's `test_ids` link to scanner records. Native runner collection and execution require a separate campaign.

## Work limits

Each assignment receives numbered excerpts and relevant catalog entries. After AirStrike reserves turns for the initial assignments, a worker can use one remaining turn for up to four related definitions. The backend resolves the references against the same authorized source index. An unavailable definition stays unresolved.

A zero-turn allowance still produces the static inventory. Unexamined surface IDs and skipped groups remain visible. An existing-test scan cannot supply missing product requirements.

## Verification

Run `cargo test -p airstrike-assessment` for offline tests. Run `cargo test -p airstrike-assessment --test live -- --ignored` to exercise both stages on temporary synthetic inputs through local Codex. The live tests use two model turns.
