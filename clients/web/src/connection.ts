export class ApiError extends Error {
  readonly code: string
  readonly status: number

  constructor(message: string, code: string, status = 0) {
    super(message)
    this.name = 'ApiError'
    this.code = code
    this.status = status
  }
}

function trustedOrigin(raw: string) {
  const url = new URL(raw)
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)
  if (url.protocol !== 'https:' && !(url.protocol === 'http:' && local)) {
    throw new Error('Serve AirStrike over HTTPS or on localhost to protect the access token.')
  }
  if (url.username || url.password || url.pathname !== '/' || url.search || url.hash) {
    throw new Error('Use an origin without a path, query or credentials in airstrike.json.')
  }
  return url.origin
}

export async function deployment() {
  const origin = trustedOrigin(location.origin)
  const response = await fetch('./airstrike.json', {
    credentials: 'omit',
    cache: 'no-store',
    redirect: 'error',
    signal: AbortSignal.timeout(10_000),
  })
  if (response.status === 404) return { origin, openAccess: false }
  if (!response.ok) throw new Error(`Could not load airstrike.json (HTTP ${response.status}).`)
  const config: unknown = await response.json()
  if (
    typeof config !== 'object' ||
    !config ||
    !('apiOrigin' in config) ||
    typeof config.apiOrigin !== 'string'
  ) {
    throw new Error('Set apiOrigin in airstrike.json. Use an empty string for this site.')
  }
  const server = config.apiOrigin ? trustedOrigin(config.apiOrigin) : origin
  return {
    origin: server,
    openAccess: server === origin && response.headers.get('x-airstrike-access') === 'open',
  }
}

const pending = (origin: string) => 'airstrike.pending:' + origin

export function sessionToken(origin: string, update?: string | null) {
  const key = 'airstrike.session:' + origin
  try {
    if (update !== undefined && (update === null || update !== sessionStorage.getItem(key))) {
      sessionStorage.removeItem(pending(origin))
    }
    if (update === null) sessionStorage.removeItem(key)
    else if (update !== undefined) sessionStorage.setItem(key, update)
    return sessionStorage.getItem(key)
  } catch {
    return null
  }
}

type RequestConfig = {
  signal?: AbortSignal
  method?: 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE'
  data?: unknown
  format?: 'text' | 'blob'
  readOnly?: boolean
}

async function failure(response: Response) {
  const details: unknown = await response.json().catch(() => null)
  if (
    details &&
    typeof details === 'object' &&
    'message' in details &&
    typeof details.message === 'string'
  ) {
    const code = 'code' in details && typeof details.code === 'string' ? details.code : 'server'
    return new ApiError(details.message, code, response.status)
  }
  const message =
    response.status === 401
      ? 'The server rejected this access token.'
      : `The server returned HTTP ${response.status}. Check the connection and try again.`
  return new ApiError(message, 'http', response.status)
}

async function fingerprint(method: string, path: string, body: string | undefined) {
  const bytes = new TextEncoder().encode(JSON.stringify([method, path, body]))
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))
  return Array.from(hash, (byte) => byte.toString(16).padStart(2, '0')).join('')
}

// Pending request keys belong to one authenticated session. A retry after a
// dropped response can recover the original receipt even after switching Targets.
export class Connection {
  readonly origin: string
  readonly #token: string | null
  readonly #onExpired: () => void
  readonly #lifetime = new AbortController()
  readonly #uncertain = new Map<string, string>()

  constructor(origin: string, token: string | null, onExpired: () => void = () => {}) {
    this.origin = trustedOrigin(origin)
    this.#token = token
    this.#onExpired = onExpired
    if (sessionToken(this.origin) === token) {
      try {
        const saved = JSON.parse(sessionStorage.getItem(pending(this.origin)) ?? '{}')
        for (const [hash, key] of Object.entries(saved)) {
          if (
            /^[a-f0-9]{64}$/.test(hash) &&
            typeof key === 'string' &&
            /^[a-f0-9-]{36}$/.test(key)
          ) {
            this.#uncertain.set(hash, key)
          }
        }
      } catch {
        // Unavailable or malformed session data must not prevent sign-in.
      }
    }
  }

  #persist() {
    if (this.#lifetime.signal.aborted || sessionToken(this.origin) !== this.#token) return
    try {
      const key = pending(this.origin)
      if (this.#uncertain.size)
        sessionStorage.setItem(key, JSON.stringify(Object.fromEntries(this.#uncertain)))
      else sessionStorage.removeItem(key)
    } catch {
      // The in-memory map still protects retries until this page closes.
    }
  }

  close() {
    this.#lifetime.abort()
    this.#uncertain.clear()
  }

  async request<T>(
    path: string,
    { method = 'GET', data, signal, format, readOnly }: RequestConfig = {},
  ): Promise<T> {
    const lifetime = this.#lifetime.signal
    const abort = AbortSignal.any([
      lifetime,
      AbortSignal.timeout(60_000),
      ...(signal ? [signal] : []),
    ])
    const headers = new Headers()
    if (this.#token !== null) headers.set('Authorization', 'Bearer ' + this.#token)
    const body = data === undefined ? undefined : JSON.stringify(data)
    if (body !== undefined) headers.set('Content-Type', 'application/json')
    const identity = method === 'GET' || readOnly ? null : await fingerprint(method, path, body)
    abort.throwIfAborted()
    if (identity) {
      const key = this.#uncertain.get(identity) ?? crypto.randomUUID()
      this.#uncertain.set(identity, key)
      this.#persist()
      headers.set('Idempotency-Key', key)
    } else if (method !== 'GET') headers.set('Idempotency-Key', crypto.randomUUID())
    const forgetKey = () => {
      if (identity && this.#uncertain.get(identity) === headers.get('Idempotency-Key')) {
        this.#uncertain.delete(identity)
        this.#persist()
      }
    }
    try {
      const response = await fetch(`${this.origin}/api/v1${path}`, {
        method,
        body,
        headers,
        signal: abort,
        credentials: 'omit',
        redirect: 'error',
        cache: 'no-store',
        referrerPolicy: this.#token === null ? 'same-origin' : 'no-referrer',
      })
      if (!response.ok) {
        if (response.status < 500 && response.status !== 408) forgetKey()
        const error = await failure(response)
        if (response.status === 401 && !lifetime.aborted) {
          this.close()
          this.#onExpired()
        }
        throw error
      }
      const value: unknown =
        response.status === 204
          ? undefined
          : format === 'text'
            ? await response.text()
            : format === 'blob'
              ? await response.blob()
              : await response.json()
      forgetKey()
      return value as T
    } catch (error) {
      if (error instanceof ApiError || signal?.aborted || lifetime.aborted) throw error
      if (identity)
        throw new ApiError(
          'Delivery is uncertain. Check the current state, then retry the same request to recover its receipt.',
          'uncertain',
        )
      if (error instanceof SyntaxError)
        throw new ApiError(
          'Expected an AirStrike API response. Check the server origin.',
          'invalid_response',
        )
      throw new ApiError(
        'Could not reach the AirStrike server. Check your connection and try again.',
        'offline',
      )
    }
  }
}
