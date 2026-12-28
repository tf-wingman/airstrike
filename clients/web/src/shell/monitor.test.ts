import { afterEach, expect, it, vi } from 'vitest'
import { ApiError, type Api } from '../api'
import { monitor } from './monitor'

const id = '0194403d-3000-729d-8bc8-943947110798'
const detail = { target: { id } }
const fixture = () => {
  const bound = {
    detail: vi.fn().mockResolvedValue(detail),
    bindings: vi.fn().mockResolvedValue([]),
    runs: vi.fn().mockResolvedValue([]),
    openRuns: vi.fn().mockResolvedValue([]),
    run: vi.fn(),
    events: vi.fn().mockResolvedValue({ next: 0, more: false, entries: [] }),
  }
  const target = vi.fn().mockReturnValue(bound)
  const api = { target } as unknown as Api
  const update = vi.fn()
  vi.useFakeTimers()
  return { bound, target, api, update }
}

afterEach(() => vi.useRealTimers())

it('coalesces reference events only for watched runs and stops after collapse', async () => {
  const { bound, api, update } = fixture()
  const event = { kind: 'judge_reference.recorded', run_id: 'one' }
  bound.events
    .mockResolvedValueOnce({ next: 10, more: false, entries: [] })
    .mockResolvedValueOnce({
      next: 13,
      more: false,
      entries: [event, { kind: 'run.finished', run_id: 'other' }, event],
    })
    .mockResolvedValueOnce({ next: 14, more: false, entries: [event] })
  const feed = monitor(api, id, update)
  const refresh = vi.fn()
  const other = vi.fn()
  const close = feed.watchReferences('one', refresh)
  feed.watchReferences('other', other)
  await vi.advanceTimersByTimeAsync(5)
  expect(refresh).toHaveBeenCalledOnce()
  expect(other).not.toHaveBeenCalled()
  close()
  await vi.advanceTimersByTimeAsync(600)
  expect(refresh).toHaveBeenCalledOnce()
  feed.close()
})

it('serializes paging and polling, coalescing repeated clicks without losing older runs', async () => {
  const { bound, api, update } = fixture()
  const rows = Array.from({ length: 218 }, (_, i) => ({
    target_id: id,
    id: 'test-' + i,
    revision: 1,
    status: 'finished',
  }))
  bound.runs.mockImplementation(async ({ before, limit }) => {
    const first = before ? rows.findIndex((item) => item.id === before) + 1 : 0
    return rows.slice(first, first + limit)
  })
  bound.run.mockResolvedValue(rows[0])
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  expect(update.mock.lastCall?.[0].data.runs).toHaveLength(50)
  const older = feed.loadOlderRuns()
  expect(update.mock.lastCall?.[0].loadingOlder).toBe(true)
  await Promise.all([older, feed.loadOlderRuns(), feed.refresh()])
  expect(update.mock.lastCall?.[0].data.runs).toEqual(rows.slice(0, 100))
  expect(bound.run).toHaveBeenCalledOnce()
  expect(bound.runs).toHaveBeenCalledTimes(3)
  expect(bound.runs).toHaveBeenLastCalledWith({ limit: 1 })
  await Promise.all([feed.refresh(), feed.loadOlderRuns()])
  expect(update.mock.lastCall?.[0].data.runs).toEqual(rows.slice(0, 150))
  expect(update.mock.lastCall?.[0].loadingOlder).toBe(false)
  feed.close()
})

it('keeps the current page on paging failures and clears it when access changes', async () => {
  const { bound, api, update } = fixture()
  const rows = Array.from({ length: 51 }, (_, i) => ({ target_id: id, id: String(i) }))
  bound.runs
    .mockResolvedValueOnce(rows)
    .mockRejectedValueOnce(new ApiError('History unavailable', 'offline'))
    .mockRejectedValueOnce(new ApiError('Membership revoked', 'forbidden', 403))
  bound.run.mockResolvedValue(rows[0])
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  await feed.loadOlderRuns()
  expect(update.mock.lastCall?.[0].olderError).toBe('History unavailable')
  expect(update.mock.lastCall?.[0].data.runs).toHaveLength(50)
  await feed.loadOlderRuns()
  expect(update.mock.lastCall?.[0].data).toBeUndefined()
  feed.close()
})

it('resumes a Target cursor, drains pending pages and coalesces notifications', async () => {
  const { bound, api, update, target } = fixture()
  bound.events
    .mockResolvedValueOnce({ next: 1000000, more: false })
    .mockResolvedValueOnce({ next: 1000003, more: true })
    .mockResolvedValueOnce({ next: 1000006, more: false })
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  expect(bound.events).toHaveBeenNthCalledWith(1, { tail: true })
  expect(bound.events.mock.invocationCallOrder[0]).toBeLessThan(
    bound.detail.mock.invocationCallOrder[0],
  )
  expect(bound.events).toHaveBeenNthCalledWith(
    2,
    expect.objectContaining({ after: 1000000, wait_ms: 20000 }),
  )
  expect(bound.events).toHaveBeenNthCalledWith(
    3,
    expect.objectContaining({ after: 1000003, wait_ms: 0 }),
  )
  expect(update).toHaveBeenCalledTimes(2)
  expect(update.mock.calls[1][0].eventTick).toBe(2)
  feed.close()
  expect(target.mock.calls[0][1].aborted).toBe(true)
  await vi.advanceTimersByTimeAsync(30_000)
  expect(bound.events).toHaveBeenCalledTimes(3)
})

it('retries a failed initial cursor without requesting the full event history', async () => {
  const { bound, api, update } = fixture()
  bound.events.mockRejectedValueOnce(new ApiError('Offline', 'offline'))
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  expect(update.mock.lastCall?.[0].error).toBe('Offline')
  expect(bound.detail).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(4000)
  expect(bound.events).toHaveBeenNthCalledWith(2, { tail: true })
  expect(update.mock.lastCall?.[0].error).toBe('')
  feed.close()
})

it('keeps stale data during a disconnect, clears it when access is denied', async () => {
  const { bound, api, update } = fixture()
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  bound.detail.mockRejectedValueOnce(new ApiError('Offline', 'offline'))
  await feed.refresh()
  expect(update.mock.lastCall?.[0]).toMatchObject({ error: 'Offline', data: { snapshot: detail } })
  bound.detail.mockRejectedValueOnce(new ApiError('Removed', 'forbidden', 403))
  await feed.refresh()
  expect(update.mock.lastCall?.[0]).toMatchObject({ error: 'Removed', data: undefined })
  feed.close()
})

it('suppresses an in-flight read after switching Targets', async () => {
  const { api, update } = fixture()
  const feed = monitor(api, id, update)
  feed.close()
  await vi.advanceTimersByTimeAsync(10)
  expect(update).not.toHaveBeenCalled()
})

it('rejects inconsistent run records before publishing them', async () => {
  const { bound, api, update } = fixture()
  bound.runs.mockResolvedValue([{ id: 'run', target_id: id }])
  bound.run.mockResolvedValue({ id: 'run', target_id: 'other' })
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  expect(update.mock.lastCall?.[0].data).toBeUndefined()
  expect(update.mock.lastCall?.[0].error).toContain('different Target')
  feed.close()
})
