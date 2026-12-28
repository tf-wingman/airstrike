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

it('resumes a Target cursor, drains pending pages and coalesces notifications', async () => {
  const { bound, api, update, target } = fixture()
  bound.events
    .mockResolvedValueOnce({ next: 3, more: true })
    .mockResolvedValueOnce({ next: 6, more: false })
  const feed = monitor(api, id, update)
  await vi.advanceTimersByTimeAsync(5)
  expect(bound.events).toHaveBeenNthCalledWith(2, expect.objectContaining({ after: 3, wait_ms: 0 }))
  expect(update).toHaveBeenCalledTimes(2)
  expect(update.mock.calls[1][0].eventTick).toBe(2)
  feed.close()
  expect(target.mock.calls[0][1].aborted).toBe(true)
  await vi.advanceTimersByTimeAsync(30_000)
  expect(bound.events).toHaveBeenCalledTimes(2)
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
