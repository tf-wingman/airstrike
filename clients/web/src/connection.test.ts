import { afterEach, expect, it, vi } from 'vitest'
import { Connection, deployment } from './connection'

const origin = 'https://tests.example'
const connection = () => new Connection(origin, 'fixture')
afterEach(() => vi.unstubAllGlobals())

it('allows only same-site config with an HTTPS or local backend origin', async () => {
  vi.stubGlobal('location', { origin })
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ apiOrigin: '' }))
    .mockResolvedValueOnce(Response.json({ apiOrigin: 'http://127.0.0.1:8484' }))
  vi.stubGlobal('fetch', fetch)
  expect(await deployment()).toBe(origin)
  expect(await deployment()).toBe('http://127.0.0.1:8484')
  for (const invalid of [
    'http://test.example',
    'https://user@host.example',
    'https://host.example/path',
  ]) {
    expect(() => new Connection(invalid, 'test')).toThrow()
  }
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
