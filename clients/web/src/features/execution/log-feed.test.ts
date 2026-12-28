// @vitest-environment jsdom
import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError } from '../../connection'
import type { LogEntry, LogPage } from '../../generated'
import { useLogFeed } from './log-feed'

function page(numbers: number[], more = false): LogPage {
  return {
    entries: numbers.map((sequence): LogEntry => ({
      sequence,
      run_id: 'run',
      job_id: 'job',
      attempt_id: null,
      source: 'stdout',
      level: 'info',
      message: 'line ' + sequence,
      step_key: 'example',
      observed_at: '2026-01-01T00:00:00Z',
    })),
    next: numbers.at(-1) ?? 0,
    more,
  }
}

async function advance(ms = 0) {
  await act(() => vi.advanceTimersByTimeAsync(ms))
}

beforeEach(() => {
  vi.useFakeTimers()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('log paging', () => {
  it('follows sparse sequences, retains the cursor on a disconnect and drains at completion', async () => {
    const read = vi
      .fn()
      .mockResolvedValueOnce(page([2, 5]))
      .mockRejectedValueOnce(new Error('Disconnected'))
      .mockResolvedValueOnce(page([5, 9]))
      .mockResolvedValueOnce(page([10]))
    const { result, rerender } = renderHook((live) => useLogFeed(read, live), {
      initialProps: true,
    })
    await advance()
    await advance(1500)
    expect(result.current.error).toBe('Disconnected')
    expect(result.current.entries).toHaveLength(2)
    await advance(5000)
    expect(result.current.error).toBe('')
    rerender(false)
    await advance()
    expect(result.current.entries.map((entry) => entry.sequence)).toEqual([2, 5, 9, 10])
    expect(read.mock.calls.map(([after]) => after)).toEqual([0, 5, 5, 9])
    expect(result.current.following).toBe(false)
  })

  it('can pause and inspect an earlier page without stopping or re-reading the job', async () => {
    const first = page(
      Array.from({ length: 200 }, (_, index) => index + 1),
      true,
    )
    const read = vi
      .fn()
      .mockResolvedValueOnce(first)
      .mockResolvedValueOnce(page([203]))
      .mockResolvedValueOnce(first)
      .mockResolvedValueOnce(page([203]))
    const { result } = renderHook(() => useLogFeed(read, true))
    await advance()
    await advance()
    expect(result.current.entries[0].sequence).toBe(203)
    act(() => result.current.pause())
    await advance(3000)
    expect(read).toHaveBeenCalledTimes(2)
    act(() => result.current.previous())
    await advance()
    expect(result.current.entries[0].sequence).toBe(1)
    expect(result.current.more).toBe(true)
    act(() => result.current.follow())
    await advance()
    expect(result.current.entries[0].sequence).toBe(203)
    expect(read.mock.calls.map(([after]) => after)).toEqual([0, 200, 0, 200])
  })

  it('cancels reads on unmount', async () => {
    const read = vi.fn(() => new Promise<LogPage>(() => {}))
    const { unmount } = renderHook(() => useLogFeed(read, true))
    await advance()
    unmount()
    expect(read).toHaveBeenCalledWith(0, 200, expect.objectContaining({ aborted: true }))
  })

  it('drops buffered log rows and stops polling if Target access is revoked', async () => {
    const read = vi
      .fn()
      .mockResolvedValueOnce(page([1, 2]))
      .mockRejectedValueOnce(new ApiError('Unavailable', 'forbidden', 403))
    const { result } = renderHook(() => useLogFeed(read, true))
    await advance()
    await advance(1500)
    expect(result.current.following).toBe(false)
    expect(result.current.entries).toHaveLength(0)
    expect(result.current.next).toBe(0)
    await advance(10_000)
    expect(read).toHaveBeenCalledTimes(2)
  })

  it('rejects a stalled cursor without hammering a disconnected service', async () => {
    const read = vi.fn().mockResolvedValue(page([], true))
    const { result } = renderHook(() => useLogFeed(read, true))
    await advance(4000)
    expect(read).toHaveBeenCalledTimes(1)
    expect(result.current.error).toContain('cursor')
  })
})
