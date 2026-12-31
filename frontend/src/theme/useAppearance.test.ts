// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { useAppearance } from './useAppearance'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

test('rapid choices update the same document and save in order without rewriting workflow settings', async () => {
  let finishFirst!: (response: Response) => void
  const first = new Promise<Response>(resolve => { finishFirst = resolve })
  const fetch = vi.fn()
    .mockResolvedValueOnce(Response.json({ theme: 'material-dark' }))
    .mockReturnValueOnce(first)
    .mockResolvedValueOnce(Response.json({ theme: 'solarized-dark' }))
  vi.stubGlobal('fetch', fetch)
  const { result } = renderHook(useAppearance)
  const root = document.documentElement
  await waitFor(() => expect(root.dataset.theme).toBe('material-dark'))
  await act(async () => {
    result.current.setTheme('monokai-light')
    result.current.setTheme('solarized-dark')
  })
  expect(root.dataset.theme).toBe('solarized-dark')
  expect(fetch).toHaveBeenCalledTimes(2)
  await act(async () => finishFirst(Response.json({ theme: 'monokai-light' })))
  expect(fetch.mock.calls.slice(1).map(([, options]) => JSON.parse(options.body))).toEqual([
    { theme: 'monokai-light' }, { theme: 'solarized-dark' },
  ])
  expect(root.dataset.theme).toBe('solarized-dark')
})

test('failed saves keep the local choice visible for a retry', async () => {
  vi.stubGlobal('fetch', vi.fn()
    .mockResolvedValueOnce(Response.json({ theme: 'material-light' }))
    .mockRejectedValueOnce(new Error('Offline'))
    .mockResolvedValueOnce(Response.json({ theme: 'solarized-light' })))
  const { result } = renderHook(useAppearance)
  await act(async () => result.current.setTheme('solarized-light'))
  expect(result.current.theme.id).toBe('solarized-light')
  expect(result.current.error).toContain('Offline')
  await act(async () => result.current.setTheme(result.current.theme.id))
  expect(result.current.error).toBe('')
})
