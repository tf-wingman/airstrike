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

## Inventory and placement

Only an owner can change `hosts` or `resources`. Each Host belongs to one
Target. Several Hosts may serve one Target. An alias for an enrolled Host
cannot supply a second independent pool of capacity.

| Field | How it affects a run |
| --- | --- |
| Host `binding`, `transport` | Use a key from `airstrike bindings "$target"` and its transport, `local` or `ssh`. Leave the binding empty to describe a Host you still need. The operator configures actual connections and permissions. |
| Host `test`, `build` | Set at least one to true on an enabled Host. A Host can serve both roles. |
| Host `platform`, `architecture` | Match dimensions of those names. A dimension called `host` matches the Host key. Missing attributes can block placement. |
| Host `labels`, `capacity` | String attributes and integer quantities available on this Host, for example `{"gpu":"a100"}` and `{"ram_gib":32}`. |
| Host `parallelism` | Concurrent job slots. Zero or omitted means one. Increase only when the jobs can run safely together. |
| Resource `kind`, `unit`, `capacity` | Describe the provision and its total integer quantity. Use the same units in claims. AirStrike performs no unit conversion. |
| Resource `hosts` | List the Host keys that can use the resource. An empty list allows every Host. All draw from one pool. |
| Both `disabled`, `notes` | Disable new placement and retain context. A disabled Host keeps its dedication. |

A case's `hosts` list restricts primary test placement. An empty list allows
any eligible test Host. Every case `labels` entry must match the Host.
A claim such as `"claims":{"ram_gib":4,"camera":1}` requests both quantities.
A named Resource takes precedence over same-key Host capacity. Missing
capacity blocks placement. Set `exclusive` to reserve the Hosts and claimed
resources for this job alone.

## Cases and ordered steps

- Filter a case with `when`. Use `tags` to mark coverage groups. Set
  `disabled` to keep a case out of execution while editing it.
- Case `requires` lists prerequisite case keys. Cycles are invalid. Source
  order has no effect. A prerequisite must produce verified outputs.
- Set `build` and `fixture` to operator-defined command keys as needed.
  The Executor runs the build on an eligible build Host and the fixture on
  the primary test Host before the case. A Host pin applies to test placement.
- Each enabled case needs an ordered `steps` array. A step has a unique
  `key`, optional display `name`, one `action` key and one `task`. Its
  `behaviors` are keys belonging to that action. A step can prepare an
  observation for a later step without checking a behavior itself.
- Step `requires` lists **earlier step keys in this case**. Add only the
  dependencies that must succeed. A matching refusal can pass a check
  while leaving a required output unavailable.
- Step `timeout_ms` defaults to 30,000 when omitted or zero. The absolute
  maximum is one day. Operator grants may be shorter. Step `parser` names
  an active parser clone. Omit it to keep the default worker data.

## Task kinds and inputs

Set `task.kind` explicitly. The worker checks its current grants before
invoking a task. A definition cannot grant access to a new executable,
network origin, provider or browser.

| Kind | Fields and execution |
| --- | --- |
| `echo` | `text`, optional `delay_ms`. Emit a sample string on stdout with exit code zero. Useful for exercising the test harness. |
| `command` | `command` names an enrolled command with operator-supplied executable, arguments and environment. |
| `script` | `script` contains shell source for a sandboxed `/bin/sh`. Requires a Host that explicitly permits scripts. |
| `http` | `url`, optional `method` and string `body`. GET (default), HEAD and OPTIONS require an empty body. POST, PUT, PATCH and DELETE accept a body. JSON gets the JSON content type. Redirects remain visible as responses. |
| `browser` | `url`, `steps` and optional `screenshot`. Keep a journey in one task with up to 256 [browser operations](../backend/workers/browser/README.md). Each task opens a fresh browser context. Assert a visible outcome and check exit code zero. |
| `agent` | `agent` refers to a `test_driver`. Supply a `goal` and a `rationale` explaining why adaptation matters. One isolated text turn yields stdout. Evidence of an external effect still requires a real observer. |

Use absolute HTTP or HTTPS URLs up to 8 KiB without credentials. Each echo
string, script and HTTP body is limited to 64 KiB. The worker request,
including metadata, must fit in 1 MiB.

### Parameters

`{{role}}` takes the current configuration's `role` value once. To emit it
literally, use `"\\{{role}}"` in JSON. AirStrike expands the fields below.

- Echo text, Agent goal and expected comparison values except regex and grade.
- HTTP and browser URL paths and queries. Substitutions are URL-encoded.
  The origin stays fixed.
- Plain HTTP body text or quoted string values inside a JSON body.
- Browser operation `value` for `fill`, `text` and `url`.

Command keys, shell source, browser selectors and file paths remain literal.
