# Product reports

The product test repository owns `templates/report.json`. Start with the [default layout](templates/report.json). Commit the layout with the test design. Increase `revision` when the layout changes.

One layout controls the Markdown and HTML reports. Here is a compact service report.

```json
{
  "schema_version": 1,
  "revision": 2,
  "summary": { "title": "Service checks", "group_by": "operation" },
  "report": {
    "title": "Requests and saved state",
    "group_by": "suite",
    "columns": ["duration", "native_id"]
  },
  "duration_unit": "s",
  "log": { "title": "Worker events" },
  "missing": "No record",
  "links": { "evidence": "Trace" }
}
```

Only `schema_version` and `revision` are mandatory. Omitted settings use the default layout. Unknown fields and duplicate columns are errors.

| Setting | Choices |
| --- | --- |
| `summary.group_by`, `report.group_by` | `suite`, `operation`, `target`, `case`, `outcome` |
| `report.columns` | Optional attempt columns in display order. Choose from `native_id`, `duration`, `target`, `operation`, `suite`. |
| `duration_unit` | `ms` or `s`. Both preserve millisecond precision. |
| `links` | Change the labels for `summary`, `report`, `log` and `evidence`. The renderer fixes each destination. |

The renderer treats labels as plain text. The executor supplies the verdicts. A layout cannot hide required checks, change a verdict or insert code.

## Read the counts

- **Case IDs and variants** count distinct selections. One variant on two targets gives two assignments. A retry adds an attempt.
- **Journeys** count once under their own ID. Reusing a step does not verify its entire source case.
- **Checked** means at least one required behavior check produced a verdict. **Completed** means an attempt produced all required observations and any required cleanup result. A completed test can fail.
- **Generated trials** count confirmed trials. Unknown generation stays visible. A retry can add trials. It cannot increase the number of distinct factor pairs already exercised.
- **Required gaps** count obligations in the frozen plan that lack matching evidence. A missing design link, omitted variant or unaccepted revision keeps the obligation open. The original test outcome remains visible.

## Replay

Pass the same recorded metadata, campaign, result and template to `airstrike_report::render`. The renderer uses no clock, network, agent or runner. The caller saves `summary.md`, `summary.html`, `report.md`, `report.html` and `log.md` together under the run's ignored output directory. Keep each later revision in its own subdirectory. Only the first four files belong in the stored report.

The chronological log preserves each worker's sequence. A clock correction does not change a recorded timestamp. Keep the raw evidence and the log in the local workspace. Never commit run output.
