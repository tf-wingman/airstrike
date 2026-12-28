# Browser worker

Use this optional worker for a scripted journey through one website or web app.
Each invocation starts sandboxed headless Chromium with a fresh profile. Steps in
one invocation share a tab, cookies and page state. Keep a complete signed-in
journey together. There is no facility to reuse a personal browser profile or
execute JavaScript supplied by a test case.

## Set up the test Host

Install Node.js 22.1 or newer and system Chromium on a Linux Host dedicated to
the Target. Use an unprivileged account with a working Chromium sandbox. Use a
short temporary directory path so Chromium's Unix sockets fit. Run these
commands from the repository root with Node and npm on the path.

```sh
npm ci --prefix backend/workers/browser
npm test --prefix backend/workers/browser
command -v node
realpath backend/workers/browser/bin/airstrike-browser.mjs
command -v chromium
```

The tests start disposable HTTP fixtures on loopback. Set `AIRSTRIKE_CHROMIUM`
before running them if the binary lives outside `/usr/bin/chromium`. Use the
three absolute paths for the worker profile's `browser.node`,
`browser.executable` and `browser.chromium`. Set the profile's `allowed_origins`
to the exact HTTP or HTTPS origins required by the site, its APIs and assets.
Keep the worker profile and any staged files outside the repository.

## Try a case directly

For an app at http://127.0.0.1:5173 with a Title field and a Save button, this
example checks that saving shows a confirmation. Replace the origin, URL and
locators with the ones for your test fixture.

```sh
AIRSTRIKE_BROWSER_ORIGINS='["http://127.0.0.1:5173"]' \
  backend/workers/browser/bin/airstrike-browser.mjs <<'JSON'
{
  "url": "http://127.0.0.1:5173/",
  "steps": [
    {"op":"fill","selector":{"label":"Title"},"value":"Demo"},
    {"op":"click","selector":{"role":"button","name":"Save"}},
    {"op":"text","id":"saved","selector":{"test_id":"result"},"value":"Saved Demo"}
  ]
}
JSON
```

The CLI reads one UTF-8 JSON object up to 1 MiB, waits for stdin to close and
writes one JSON line to stdout. Inside an AirStrike Case, include
`"kind":"browser"` in the task object and put the overall `timeout_ms` on the
enclosing Step. The worker sets up the environment and removes the task kind
before calling this CLI. The CLI accepts `timeout_ms` as a per-operation default
of 10,000 ms. An individual operation may override it within 1–120,000 ms. The
caller enforces the total deadline.

## Case operations

The initial URL opens automatically. Add up to 256 operations in `steps`.
An optional unique `id` appears in the receipt. Use 1–64 letters, digits,
underscores, dots or hyphens and keep secrets out of IDs.

| Operation | Fields | Behavior |
| --- | --- | --- |
| `goto` | `url` | Open an absolute URL or resolve a relative one against the current page. |
| `click` | `selector` | Wait for an actionable element and click it. |
| `fill` | `selector`, `value` | Replace an input or editable field. An empty string clears it. |
| `press` | `key`, optional `selector` | Press a key such as `Enter` or `Control+a` on a matched or focused element. |
| `upload` | `selector`, `file` | Set a file input to one staged file by basename. |
| `visible`, `hidden` | `selector` | Wait for visibility or disappearance. An absent element counts as hidden. |
| `text` | `selector`, `value` | Wait for a visible element containing a case-insensitive substring. |
| `url` | `value` | Wait for the current URL to contain the given case-sensitive substring. |
| `media` | `selector` | Wait for a visible image with positive natural width or audio/video with current data. |

Use a CSS string or a locator such as `{"role":"heading"}`,
`{"role":"button","name":"Save"}`, `{"label":"Title"}`, `{"placeholder":"Search"}`,
`{"text":"Next"}` or `{"test_id":"status"}`. These locators use exact matches.
Use `nth` on the operation to choose a zero-based match when several qualify.
End journeys with an observable assertion. A click by itself only confirms that
the interaction completed.

### Filling a field with a previous step's output

For a browser Step that declares `"requires":["reply"]`, a fill can use
`{"op":"fill","selector":"#draft","value":"{{step:reply.stdout}}"}`.
See [using step output](../../../docs/definitions.md#using-step-output) for
eligible sources and limits. The planner marks this operation with
`"data_only":true` when calling the worker. Omit the marker from authored Cases.
Ordinary scripted fills keep Playwright's normal behavior.

Use synthetic, nonsecret text. The worker checks one visible, editable text
or search input, textarea or plain contenteditable div, span or paragraph.
It checks the same element again after focus and writes plain text directly
to it. Ambiguous matches, label elements, password fields, specific autofill
purposes, sensitive field names or labels, and changes of focus or control
identity return `blocked` with `field_denied`. A label locator is fine when it
resolves to a permitted control. Field metadata cannot establish what a site
will do with the text. Only send data the destination may receive.

## Permissions and evidence

- `AIRSTRIKE_BROWSER_ORIGINS` is a required JSON array of 1–128 exact origins.
  Loopback and private origins need explicit entries too. Credentials, paths
  and wildcards are rejected. Chromium verifies TLS certificates. Service
  workers, popups and downloads are disabled or rejected. A local rejecting
  proxy backs up request interception for redirects. Disallowed ancillary
  requests increment `blocked_requests` and may leave the case successful.
  Use Host network policy to constrain DNS resolution and non-HTTP traffic.
- `AIRSTRIKE_UPLOAD_DIR` must be an absolute path to a private, operator-controlled
  directory. Stage only regular files intended for this Target directly inside
  it. The worker rejects symlinks, subpaths and files over 16 MiB.
- `"screenshot":true` requires a fresh, private `AIRSTRIKE_EVIDENCE_DIR` with an
  absolute path. On a pass or assertion failure the worker captures the
  1280×720 viewport to `browser.png` with mode 0600 and refuses to overwrite it.
  Password inputs are masked. The image can still contain sensitive values.
  Restrict access and retention like other Target evidence.

## Read the result

The receipt includes `status`, a diagnostic `code` and `steps` executed up to
the first unsuccessful operation. Each entry includes `index`, `op`, optional
`id`, `status`, `code`, `duration_ms` and any observed navigation `http_status`.
Index zero is the automatic `open`. The receipt omits page text, raw URLs,
form values and Playwright errors. A `screenshot` field names the file when
capture succeeded.

| Exit | Status | Typical cause |
| --- | --- | --- |
| 0 | `pass` | All requested operations succeeded. |
| 1 | `fail` | An expected condition timed out or a main document returned HTTP 4xx/5xx. |
| 2 | `error` | Invalid input, unavailable Chromium, a navigation error, cancellation or evidence failure. |
| 3 | `blocked` | A missing grant, denied navigation, popup, download or unavailable staged upload. |

Send SIGTERM to interrupt an active browser and allow cleanup before forcing
termination. A graceful interruption returns `cancelled`. An abrupt process
kill can leave files or an incomplete receipt behind. Reconcile the Host
before retrying a journey with side effects.
