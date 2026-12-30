# Customize Programs for a Target

[programs.json](programs.json) is the release manifest embedded in the Rust service. The [catalog](../DIRECTIVES/PROGRAM_CATALOG.md) describes its 13 core roles, three shipped extensions, two Target procedures and ten Agent roles. The authenticated `GET /api/v1/catalog` response includes role keys, starter content and release digests. A Target's own Programs live with its definition revisions in PostgreSQL. Keep private procedures and Agent instructions there.

## Clone a parser

1. Choose **Result Parser** in the Programs dashboard. Create a Target clone with its own key, such as `output-fields`.
2. Select `key_value` and `stdout`, then activate the clone. Saving a draft leaves it inactive.
3. Set the relevant step's `parser` to `output-fields`. Given a worker stream containing `result=ready`, an assertion can now check the `json` field at `/result` for the string `ready`. The original stream remains on the attempt.
4. Preview a new plan. Previous runs retain their definitions, grades and decisions. To return to the shipped parser, clear the step's parser selection before deactivating the clone.

The corresponding entry in `Definition.programs` is shown below. For a direct API edit, include the complete working definition, current revision and reason in the save request.

```json
{
  "key": "output-fields",
  "name": "Read result fields",
  "kind": "parser",
  "parent": "result_parser",
  "active": true,
  "content": "{\"format\":\"key_value\",\"source\":\"stdout\"}"
}
```

`content` is a string containing a JSON object of at most 16 KiB. Missing settings use defaults. The service validates drafts and rejects unknown settings. Keys are unique within the Target and cannot shadow a catalog role. A clone can derive from another clone in that Target with the same `kind`. Keep the source entry available. Changing the parent or kind requires a fresh key. Activate at most one collector, renderer and recovery procedure at a time. Multiple active parsers can serve different steps.

## Extension settings

| Kind | Parent key | Settings |
| --- | --- | --- |
| `collector` | `result_collector` | `require` lists any of `stdout`, `stderr`, `data`, `exit_code`, `http_status`, `files`. `steps` limits the rule to named step keys. Both default to empty arrays |
| `parser` | `result_parser` | `format` is `preserve` by default. Other choices are `json`, `json_lines` and `key_value`. `source` selects `stdout` by default or `stderr` |
| `renderer` | `report_renderer` | `title` and `subtitle` are plain text. `accent` accepts `indigo`, `teal`, `slate` or `amber` |
| `recovery` | `recovery_procedure` or empty | `max_retries` permits 0–3 additional attempts. The default is 0. Any positive value needs an explicit array of `cases` |

**Collection** inspects registered file identities and digest formats. Required outputs apply to completed case steps before custom parsing. An empty step list covers all case steps, including matching keys used by different cases. Use `data` only when the worker itself must supply non-null structured data. Use `stdout` or `stderr` for a stream required by a parser. Missing evidence produces an observation error.

**Parsing** preserves worker data unless a step selects a parser with a different format. JSON accepts a single value. JSON Lines produces an array with one complete value per line. Both reject duplicate object keys. Key-value input uses one `key=value` pair per line. The key follows the Target key syntax and the value is the entire string after the first `=`. Repeated keys, blank records, malformed JSON, null characters and streams over 64 KiB fail parsing. A partial result never replaces the original evidence.

**Rendering** accepts one line of up to 512 bytes per heading. Available placeholders are `{{run_id}}`, `{{target_id}}`, `{{run_revision}}`, `{{source_revision}}`, `{{campaign}}`, `{{host}}` and `{{verdict}}`. Templates cannot hide assertions, change verdicts, insert active markup or override the canonical JSON report.

**Recovery** allows an additional attempt only when the Executor verifies a safe first-step infrastructure failure. Current eligible cases have no build or fixture, and start with an echo or a bodyless GET, HEAD or OPTIONS request. The HTTP worker must confirm that no connection was established. A product failure, received reply or uncertain effect rules out this retry. Each permitted attempt stays in the same trial's history.

Edit scripted cases under the case definition. Configure Agents separately using the starter instructions and available provider models. Neither a Program clone nor an Agent instruction can grant new host access.

## Read and export a report

A report uses the selected run revision and its recorded assessment. Fetching one never starts a test or contacts a model. Set `TARGET_ID` and `RUN_ID` to the authorized records. Choose a new output path outside a source repository.

```sh
airstrike report "$TARGET_ID" "$RUN_ID"
airstrike report "$TARGET_ID" "$RUN_ID" --format html --output report.html
airstrike report "$TARGET_ID" "$RUN_ID" --format json --output report.json
```

The HTML file works offline and prints without navigation links. Under **Checks**, select the job and trial to see the configuration, placement and any blocker. This link works before a trial starts. Select an attempt ID to see its place in trial history. Fetch an attachment using its artifact ID and a new output filename.

```sh
airstrike artifact "$TARGET_ID" "$RUN_ID" "$ARTIFACT_ID" --output evidence.png
```

**Reading the numbers.** If a campaign selects four of eight obligations and only three receive a decision, three passes mean 50% selection, 75% evaluated coverage and 100% agreement among evaluated obligations. A blocked job can finish accounting without producing a verdict. Trial completion counts each trial once when its planned assertions have usable results, including recorded abstentions. An unavailable ratio has a zero or unknown denominator.

**Machine exports.** The JSON `schema` is `airstrike.report.v1`. `run` contains the summary, scope, plan digest and timestamps. `definition_revision`, `compiler`, `warnings`, `truncated`, `assignments` and `obligations` describe the frozen plan. `extensions` identifies active Target Programs by key, parent and digest. A configured parser step can still be skipped during execution. `metrics` carries named numerators, denominators and units. `assessment` contains the canonical decisions and counts. Use `assessment.checks[].attempt_id` to find receipts in `jobs[].trials[].attempts[]`. An unstarted assertion can have a null attempt ID.

Reports exclude scripts, Agent instructions, raw worker streams and file contents. They can still contain private Target details, comparison excerpts and Agent citations. Keep exports within the same access boundary as the run.
