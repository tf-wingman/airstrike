# HTTP test steps

Use an HTTP step to observe one API request from the worker Host. Each step
starts with a fresh client. A matcher on the Behavior determines whether
the observation passes.

## Grant the service origin

The operator adds the service to the worker profile. This example grants a
fixture listening on the worker's loopback interface.

```json
{
  "identity": "api-fixture-host",
  "allowed_origins": ["http://127.0.0.1:8080"]
}
```

An empty list denies all HTTP requests. Each entry grants the entire origin,
including all paths and supported write methods. Use dedicated test services
and disposable data. Keep production services and management endpoints
outside these grants.

- Scheme, host and effective port must match. An optional final slash and an
  explicit default port are allowed. Paths, queries, fragments, credentials,
  wildcards and alternate numeric host spellings are invalid in grants.
- Use a canonical IP literal for private services. For a loopback service,
  localhost is also supported and pinned to loopback addresses. A grant for
  localhost and a grant for its IP are distinct.
- For other hostnames the HTTP worker resolves once per step. It rejects the
  whole answer if any address falls in a restricted range, including private,
  loopback and link-local addresses. It connects using the checked addresses
  and retains the hostname for TLS verification. HTTPS requires a valid
  certificate. Environment proxy settings are ignored.

## Define the step

Set a step's `task` to the following object to observe a readiness endpoint.

```json
{
  "kind": "http",
  "url": "http://127.0.0.1:8080/ready"
}
```

A Behavior can require `http_status` to equal `200`. If the service returns
JSON, another Behavior can check `json` at pointer `/ready`.

| Input | Rules |
| --- | --- |
| `url` | Absolute HTTP or HTTPS URL up to 8 KiB. Encode spaces. URL credentials are rejected. |
| `method` | Defaults to GET. HEAD, OPTIONS, POST, PUT, PATCH and DELETE are also supported. |
| `body` | Optional UTF-8 string up to 64 KiB on POST, PUT, PATCH or DELETE. Valid JSON gets `application/json`. Other text gets `text/plain` with UTF-8. |

The client provides no custom headers, cookies or ambient authentication.
Keep credentials out of URLs and request bodies. Target definitions retain
these inputs. The HTTP adapter omits request details and response headers
from its diagnostics. A service may echo inputs in its body, so treat
response evidence as sensitive and configure worker redaction accordingly.

## Read the outcome

- A complete HTTP response records its status, UTF-8 body in `stdout` and
  parsed JSON in `data` when available. Redirects are observed without
  following them. A 403 can be an expected refusal.
- The worker requests uncompressed responses. An encoded body, invalid
  UTF-8 or a body exceeding 64 KiB produces an observer error. The worker
  keeps the received status and discards the unusable body.
- A missing or interrupted response after a write may leave its effect
  uncertain. Verify the service state before retrying. Cancellation can
  close the local connection after the service has already accepted a
  request. The HTTP adapter never retries automatically.
- A DNS lookup or connection failure before sending the request records
  an error with `{"transport":"not_connected"}` in `data`. The scheduler
  can use that observation for an explicitly enabled read-only retry.
  A lost response or an HTTP error status does not produce this marker.

Run the adapter checks with `cargo test -p airstrike-workers --lib http::`.
They use temporary loopback listeners and require no external service.
