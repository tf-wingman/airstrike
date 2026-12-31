// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { api, useResource } from '../api'
import { parseJson } from '../json'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

test('only writes use the AirStrike header and keep the exact JSON input', async () => {
  const fetch = vi.fn().mockImplementation(async () => Response.json({ success: true }))
  vi.stubGlobal('fetch', fetch)
  for (const method of ['post', 'put', 'patch', 'delete'] as const) {
    await api[method]('/api/projects', { value: null })
    expect(fetch).toHaveBeenLastCalledWith('/api/projects', expect.objectContaining({
      method: method.toUpperCase(),
      headers: expect.objectContaining({ 'X-AirStrike': '1', 'Content-Type': 'application/json' }),
      body: '{"value":null}',
    }))
  }
  await api.get('/api/projects')
  expect(fetch.mock.lastCall?.[1].headers).not.toHaveProperty('X-AirStrike')
  await expect(api.post('https://example.invalid/api/projects')).rejects.toThrow('AirStrike API path')
  expect(fetch).toHaveBeenCalledTimes(5)
})

test('errors expose the HTTP status and server detail, never proxy HTML', async () => {
  vi.stubGlobal('fetch', vi.fn()
    .mockResolvedValueOnce(Response.json({ error: 'Revision changed' }, { status: 409 }))
    .mockResolvedValueOnce(new Response('<p>proxy error</p>', { status: 502 })))
  await expect(api.patch('/api/profile')).rejects.toMatchObject({ status: 409, message: 'Revision changed' })
  await expect(api.get('/api/projects')).rejects.toThrow('Request failed (HTTP 502).')
})

test('reads exact test values and rejects unsafe edits or numeric metadata', async () => {
  const raw = '{"cases":[{"parameters":{"seed":18446744073709551615},"inputs":{"size":9007199254740993},' +
    '"expected":[-9223372036854775808],"actual":9007199254740992}]}'
  const fetch = vi.fn()
    .mockResolvedValueOnce(new Response(raw))
    .mockResolvedValueOnce(new Response('{"revision":9007199254740993}'))
    .mockResolvedValueOnce(new Response('{"actual":1e400}'))
  vi.stubGlobal('fetch', fetch)
  const tree = await api.get('/api/tree')
  expect(JSON.stringify(tree)).toBe(raw)
  await expect(api.put('/api/tree', tree)).rejects.toThrow('Cannot save')
  await expect(api.post('/api/check', { actual: Number.MAX_SAFE_INTEGER + 1 })).rejects.toThrow('Cannot save')
  await expect(api.get('/api/tree')).rejects.toThrow('safe range')
  await expect(api.get('/api/check')).rejects.toThrow('cannot display')
  expect(fetch).toHaveBeenCalledTimes(3)
})

test('keeps safe integer limits and quoted values and rejects unsafe input at any depth', () => {
  const input = '[-9007199254740991,9007199254740991,"18446744073709551615",0.5,null]'
  expect(JSON.stringify(parseJson(input))).toBe(input)
  for (const value of ['9007199254740992', '-9007199254740993', '18446744073709551615', '1e400']) {
    expect(() => parseJson('{"data":[' + value + ']}')).toThrow('Cannot save')
  }
  expect(() => parseJson('[')).toThrow(SyntaxError)
})

test('a browser without JSON source context cannot display an unsafe integer', () => {
  const parse = JSON.parse
  vi.spyOn(JSON, 'parse').mockImplementationOnce((text, revive) =>
    parse(text, (key, value) => revive!(key, value)))
  expect(() => parseJson('{"actual":9007199254740993}', 'response')).toThrow('cannot display')
})

test('a delayed refresh cannot replace the report returned by a newer observation', async () => {
  let finish!: (response: Response) => void
  const pending = new Promise<Response>(resolve => { finish = resolve })
  vi.stubGlobal('fetch', vi.fn()
    .mockResolvedValueOnce(Response.json({ generation: 1 }))
    .mockReturnValueOnce(pending)
    .mockResolvedValueOnce(Response.json({ generation: 3 })))
  const { result } = renderHook(() => useResource<{ generation: number }>('/api/projects/p/runs/r'))
  await waitFor(() => expect(result.current.data?.generation).toBe(1))
  act(result.current.reload)
  expect(result.current.loading).toBe(true)
  act(() => result.current.replace({ generation: 2 }))
  await act(async () => finish(Response.json({ generation: 1 })))
  expect(result.current).toMatchObject({ data: { generation: 2 }, loading: false, error: null })
  act(result.current.reload)
  await waitFor(() => expect(result.current.data?.generation).toBe(3))
})

test('switching products discards previous data and late responses', async () => {
  let resolveLate!: (response: Response) => void
  const late = new Promise<Response>(resolve => { resolveLate = resolve })
  const fetch = vi.fn()
    .mockResolvedValueOnce(Response.json('one'))
    .mockReturnValueOnce(late)
    .mockResolvedValueOnce(Response.json('three'))
    .mockRejectedValueOnce(new Error('Offline'))
  vi.stubGlobal('fetch', fetch)
  const { result, rerender } = renderHook((path: string | null) => useResource<string>(path), {
    initialProps: '/api/projects/1' as string | null,
  })
  await waitFor(() => expect(result.current.data).toBe('one'))
  rerender('/api/projects/2')
  expect(result.current.data).toBeUndefined()
  rerender('/api/projects/3')
  await waitFor(() => expect(result.current.data).toBe('three'))
  expect(fetch.mock.calls[1][1].signal.aborted).toBe(true)
  await act(async () => resolveLate(Response.json('two')))
  expect(result.current.data).toBe('three')
  act(result.current.reload)
  await waitFor(() => expect(result.current.error).toBe('Offline'))
  expect(result.current.data).toBe('three')
  rerender(null)
  expect(result.current).toMatchObject({ data: undefined, loading: false, error: null })
})
