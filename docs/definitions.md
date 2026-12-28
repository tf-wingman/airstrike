# Writing a Target definition

A definition describes one Target's inventory, promises and executable cases.
Preview turns it into a plan. Each run retains the definition it accepted,
so a later edit leaves earlier checks and reports intact.

Use a client editor, or export JSON with `airstrike definition "$target"`.
Import replaces the entire working definition at the specified revision.
Omitted collections become empty. The CLI's `--keep-agents` preserves existing
Agent settings and adds only new Agent keys. Keep live definitions outside
Git and keep credentials out of fields, test inputs, URLs and logs.
The [CLI tour](../examples/README.md) walks through import, preview and replay.

## A complete example

This definition checks AirStrike's parameter expansion and a Target-owned
parser using sample receipts. The default local worker can run it when the
`local` binding is available to this Target. A full preview creates two
assignments from one case. Selecting the `viewer` Campaign creates one.

```json
{
  "hosts": [{"key": "runner", "name": "Runner", "binding": "local", "test": true}],
  "dimensions": [{"key": "role", "name": "Role", "values": ["viewer", "editor"]}],
  "actions": [{"key": "read", "name": "Read session receipt"}],
  "behaviors": [{
    "key": "role-visible", "name": "Session reports its role", "action": "read",
    "check": {"field": "json", "pointer": "/role", "comparison": "equals", "value": "{{role}}"}
  }],
  "cases": [{
    "key": "session", "name": "Inspect session", "tags": ["regression"],
    "steps": [{
      "key": "receipt", "action": "read", "behaviors": ["role-visible"],
      "task": {"kind": "echo", "text": "role={{role}}"}, "parser": "receipt-fields"
    }]
  }],
  "programs": [{
    "key": "receipt-fields", "name": "Receipt fields", "kind": "parser",
    "parent": "result_parser", "content": "{\"format\":\"key_value\"}", "active": true
  }],
  "campaigns": [{"key": "viewer", "name": "Viewer", "when": {"role": ["viewer"]}}]
}
```

For the viewer, the task emits `role=viewer`. The parser turns that line into
`{"role":"viewer"}`. The check reads `/role` and compares it with `viewer`.
To observe an application, replace the echo task with a named command
that prints an independent receipt.

## Keys and values

Use a stable `key` in every collection and on each step. Keys are unique
within their collection, or within a case for steps. Use 1–64 ASCII letters,
digits, periods, underscores or hyphens, starting with a letter or digit.
References are case-sensitive. Change the display `name` to relabel a record.
Use `description` for context on actions, behaviors, cases and Campaigns.

Each `when` maps dimension keys to lists of accepted values. Values within a
list are alternatives. All named dimensions must match. Omit a dimension to
allow every value. An empty list, a repeated value or an unknown key fails
validation. Save dependent edits together so references still resolve.
