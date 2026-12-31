import { afterEach, expect, it, vi } from 'vitest'
import { Connection, deployment, sessionToken } from './connection'

const origin = 'https://tests.example'
const connection = () => new Connection(origin, 'fixture')
afterEach(() => vi.unstubAllGlobals())

it('allows only same-site config with an HTTPS or local backend origin', async () => {
  vi.stubGlobal('location', { origin })
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ apiOrigin: '' }))
    .mockResolvedValueOnce(
      Response.json(
        { apiOrigin: 'http://127.0.0.1:8484' },
        {
          headers: { 'x-airstrike-access': 'open' },
        },
      ),
    )
    .mockResolvedValueOnce(new Response(null, { status: 404 }))
  vi.stubGlobal('fetch', fetch)
  expect(await deployment()).toEqual({ origin, openAccess: false })
  expect(await deployment()).toEqual({ origin: 'http://127.0.0.1:8484', openAccess: false })
  expect(await deployment()).toEqual({ origin, openAccess: false })
  for (const invalid of [
    'http://test.example',
    'https://user@host.example',
    'https://host.example/path',
  ]) {
    expect(() => new Connection(invalid, 'test')).toThrow()
  }
})

it('sends open writes without credentials and keeps the same receipt on retry', async () => {
  const fetch = vi
    .fn()
    .mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValueOnce(Response.json({}))
  vi.stubGlobal('fetch', fetch)
  const client = new Connection(origin, null)
  const send = () => client.request('/targets', { method: 'POST', data: { name: 'Example' } })
  await expect(send()).rejects.toMatchObject({ code: 'uncertain' })
  await send()
  const first = fetch.mock.calls[0][1]
  const second = fetch.mock.calls[1][1]
  expect(first.headers.has('Authorization')).toBe(false)
  expect(first.credentials).toBe('omit')
  expect(first.headers.get('Idempotency-Key')).toBeTruthy()
  expect(second.headers.get('Idempotency-Key')).toBe(first.headers.get('Idempotency-Key'))
})

it('uses a bearer header, disallows redirects, cookies and credential caching', async () => {
  const fetch = vi.fn().mockResolvedValue(Response.json({ id: '1' }))
  vi.stubGlobal('fetch', fetch)
  await connection().request('/me')
  const [url, init] = fetch.mock.calls[0]
  expect(url).toBe('https://tests.example/api/v1/me')
  expect(init.headers.get('Authorization')).toBe('Bearer fixture')
  expect(init.headers.has('Idempotency-Key')).toBe(false)
  expect(init).toMatchObject({ redirect: 'error', cache: 'no-store', credentials: 'omit' })
})

it('reuses a mutation key only for the same uncertain operation', async () => {
  const fetch = vi
    .fn()
    .mockRejectedValueOnce(new Error('offline'))
    .mockImplementation(() => Response.json({ ok: true }))
  vi.stubGlobal('fetch', fetch)
  const client = connection()
  const request = (id: string, text: string) =>
    client.request('/targets/' + id, { method: 'POST', data: { text } })
  await expect(request('A', 'one')).rejects.toMatchObject({ code: 'uncertain' })
  await request('A', 'two')
  await request('B', 'one')
  await request('A', 'one')
  await request('A', 'one')
  const keys = fetch.mock.calls.map(([, init]) => init.headers.get('Idempotency-Key'))
  expect(keys[0]).toBeTruthy()
  expect(keys[3]).toBe(keys[0])
  expect(new Set(keys).size).toBe(4)
})

it('expires a session on unauthorized responses and rejects later calls', async () => {
  const expire = vi.fn()
  const client = new Connection(origin, 'fixture', expire)
  const fetch = vi
    .fn()
    .mockResolvedValue(Response.json({ code: 'unauthorized', message: 'Expired' }, { status: 401 }))
  vi.stubGlobal('fetch', fetch)
  await expect(client.request('/catalog')).rejects.toMatchObject({
    code: 'unauthorized',
    status: 401,
  })
  await expect(client.request('/targets')).rejects.toThrow()
  expect(expire).toHaveBeenCalledOnce()
  expect(fetch).toHaveBeenCalledOnce()
})

it('keeps only opaque request hashes and receipt keys across a same-session reload', async () => {
  const storage = new Map<string, string>()
  vi.stubGlobal('sessionStorage', {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  })
  const fetch = vi
    .fn()
    .mockRejectedValueOnce(new Error('offline'))
    .mockImplementation(() => Response.json({ ok: true }))
  vi.stubGlobal('fetch', fetch)
  sessionToken(origin, 'fixture')
  const original = connection()
  const send = (client: Connection) =>
    client.request('/targets/project/messages', {
      method: 'POST',
      data: { content: 'private turn' },
    })
  await expect(send(original)).rejects.toMatchObject({ code: 'uncertain' })
  original.close()
  const pending = storage.get('airstrike.pending:' + origin)
  const key = fetch.mock.calls[0][1].headers.get('Idempotency-Key')
  expect(pending).toContain(key)
  expect(pending).not.toContain('private turn')
  expect(pending).not.toContain('project')
  await send(connection())
  expect(fetch.mock.calls[1][1].headers.get('Idempotency-Key')).toBe(key)
  expect(storage.size).toBe(1)
  fetch.mockRejectedValueOnce(new Error('offline'))
  await expect(send(connection())).rejects.toThrow()
  sessionToken(origin, null)
  expect(storage.size).toBe(0)
})
