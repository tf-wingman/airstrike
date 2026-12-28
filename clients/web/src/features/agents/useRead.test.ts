// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { useRead } from './useRead'

afterEach(cleanup)

it('cancels a previous Target read and hides its data even if the old request completes', async () => {
  let finish!: (value: string) => void
  const slow = new Promise<string>((resolve) => {
    finish = resolve
  })
  const read = vi.fn((_signal: AbortSignal) => slow).mockResolvedValueOnce('old data')
  const { result, rerender } = renderHook((scope: string) => useRead(scope, read), {
    initialProps: 'a',
  })
  await waitFor(() => expect(result.current.data).toBe('old data'))
  act(() => result.current.reload())
  read.mockResolvedValueOnce('current data')
  rerender('b')
  expect(result.current.data).toBeUndefined()
  expect(read.mock.calls[1]?.[0].aborted).toBe(true)
  await act(async () => finish('late reply'))
  expect(result.current.data).toBe('current data')
})

it('coalesces event bursts without dropping the final update or hiding stale data on failure', async () => {
  let finish!: (value: string) => void
  const slow = new Promise<string>((resolve) => {
    finish = resolve
  })
  const read = vi.fn().mockReturnValueOnce(slow).mockRejectedValueOnce(new Error('Disconnected'))
  const { result, rerender } = renderHook((tick: number) => useRead('thread', read, tick), {
    initialProps: 1,
  })
  rerender(2)
  rerender(3)
  expect(read).toHaveBeenCalledOnce()
  await act(async () => finish('previous reply'))
  expect(read).toHaveBeenCalledTimes(2)
  expect(result.current).toMatchObject({
    data: 'previous reply',
    error: 'Disconnected',
    loading: false,
  })
  read.mockResolvedValueOnce('current reply')
  act(() => result.current.reload())
  await waitFor(() => expect(result.current.data).toBe('current reply'))
  expect(result.current.error).toBeUndefined()
})
