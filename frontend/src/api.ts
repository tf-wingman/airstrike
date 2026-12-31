export type Method = { key: string; name: string; description: string; enabled: boolean }
export type Resource = { key: string; name: string; detail: string }
export type Host = { key: string; name: string; detail: string; resources: string[]; disabled: string[] }
export type Operation = { key: string; name: string; expected: string }
export type Test = {
  version: number
  program?: { inputs: string[]; tool: string; checks: unknown[] }
  key: string
  name: string
  category: string
  method: string
  active: boolean
  expected: string
  steps: string[]
  source: string
  resources: string[]
  resource?: Resource
  operations?: Operation[]
  hosts: string[]
  timeout: number
}
export type Status = 'passed' | 'failed' | 'blocked' | 'queued' | 'running'
export type Review = { diagnosis: string; decision: string; reason: string; at: string }
export type Check = {
  version?: number
  review?: Pick<Review, 'decision' | 'at'>
  key: string
  name: string
  status: Status
  host: string
  resource?: string
  summary: string
}
export type Run = { id: string; startedAt: string; finishedAt: string | null; results: Check[] }
export type Detail = {
  id: string
  reviews: Review[]
  test: Test
  host: Host
  status: Status
  durationMs: number | null
  summary: string
  evidence: string
  revision: string
}
export type Workspace = {
  key: string
  name: string
  methods: Method[]
  hosts: Host[]
  resources: Resource[]
  cases: Test[]
  runs: Run[]
}
export type Action =
  | { kind: 'run' | 'add' | 'enable'; keys: string[] }
  | { kind: 'draft'; keys: string[]; token: string; preview: Test }
export type Answer = { message: string; action?: Action | null }

export async function api<T>(path: string, body?: unknown): Promise<T> {
  const res = await fetch(
    '/api/' + path,
    body
      ? {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
        }
      : {},
  )
  if (!res.ok) {
    const payload = await res.json().catch(() => null)
    throw new Error(payload?.error ?? 'Could not complete this request. Try again.')
  }
  return res.status === 204 ? (undefined as T) : res.json()
}
export function enabled(data: Workspace, test: Test) {
  return test.hosts.length > 0 && test.active && data.methods.some((m) => m.key === test.method && m.enabled)
}
export function count(n: number, word: string) {
  return n + ' ' + word + (n === 1 ? '' : 's')
}
export function latest(data: Workspace, test: Test) {
  return data.runs.find((r) => r.results.some((c) => c.key === test.key && (c.version ?? 0) === test.version))
}
export function verdict(results: Check[]) {
  return (
    (['failed', 'blocked', 'running', 'queued', 'passed'] as const).find((s) =>
      results.some((c) => c.status === s),
    ) ?? 'untested'
  )
}

export function assignments(data: Workspace, cases: Test[]) {
  return data.hosts.flatMap((host) =>
    data.resources
      .filter((r) => host.resources.includes(r.key))
      .map((resource) => ({
        host,
        resource,
        key: host.key + '/' + resource.key,
        disabled: host.disabled.includes(resource.key),
        tests: cases.filter((c) => c.resources.includes(resource.key)),
      })),
  )
}
