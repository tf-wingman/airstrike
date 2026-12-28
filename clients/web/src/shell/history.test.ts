import { expect, it, vi } from 'vitest'
import type { TargetApi } from '../api'
import { sample, summary } from '../features/execution/tests/run'
import { olderHistory, recentHistory } from './history'

function fixture(size = 227) {
  const base = summary(sample())
  const rows = Array.from({ length: size }, (_, index) => ({ ...base, id: 'run-' + index }))
  const runs = vi.fn(async ({ limit, before }: { limit: number; before?: string }) => {
    const start = before ? rows.findIndex((row) => row.id === before) + 1 : 0
    return rows.slice(start, start + limit)
  })
  const openRuns = vi.fn(async () => rows.filter((row) => row.finished_at === null))
  const runSummary = vi.fn(async (id: string) => rows.find((row) => row.id === id))
  const api = { runs, openRuns, runSummary } as unknown as TargetApi
  return { api, rows, runs, openRuns, runSummary }
}

it('loads 227 summaries in order, keeps expanded history and checks only the head on refresh', async () => {
  const { api, rows, runs } = fixture()
  let state = await recentHistory(api, 'project')
  expect(state.runs).toEqual(rows.slice(0, 50))
  for (const length of [100, 150, 200, 227]) {
    const before = state.runs.at(-1)?.id
    state = await olderHistory(api, 'project', state)
    expect(state.runs).toEqual(rows.slice(0, length))
    expect(runs).toHaveBeenLastCalledWith({ limit: 51, before })
  }
  expect(state.hasOlderRuns).toBe(false)
  state = await recentHistory(api, 'project', state)
  expect(runs).toHaveBeenLastCalledWith({ limit: 1 })
  rows.unshift({ ...rows[0], id: 'new' })
  state = await recentHistory(api, 'project', state)
  expect(state.runs).toEqual(rows)
  expect(state.hasOlderRuns).toBe(false)
})

it('knows when an exact final page has been reached', async () => {
  const { api } = fixture(100)
  const state = await recentHistory(api, 'project')
  expect((await olderHistory(api, 'project', state)).hasOlderRuns).toBe(false)
})

it('bounds a busy live window to the requested pages and keeps the cursor contiguous', async () => {
  const { api, rows } = fixture(100)
  let state = await recentHistory(api, 'project')
  state = await olderHistory(api, 'project', state)
  for (let n = 0; n < 130; n++) {
    rows.unshift({ ...rows[0], id: 'new-' + n })
    state = await recentHistory(api, 'project', state)
  }
  expect(state.runs).toEqual(rows.slice(0, 100))
  expect(state.hasOlderRuns).toBe(true)
  expect((await olderHistory(api, 'project', state)).runs).toEqual(rows.slice(0, 150))
})

it('refreshes older open and newly closed jobs without rereading completed history', async () => {
  const { api, rows, runSummary } = fixture()
  rows[211] = { ...rows[211], status: 'stopped', finished_at: null }
  let state = await recentHistory(api, 'project')
  expect(state.openRuns).toEqual([rows[211]])
  while (state.hasOlderRuns) state = await olderHistory(api, 'project', state)
  rows[211] = { ...rows[211], status: 'running', revision: 10 }
  state = await recentHistory(api, 'project', state)
  expect(state.runs[211].status).toBe('running')
  expect(runSummary).not.toHaveBeenCalled()
  rows[211] = { ...rows[211], status: 'finished', revision: 11, finished_at: rows[0].finished_at }
  state = await recentHistory(api, 'project', state)
  expect(state.runs[211]).toEqual(rows[211])
  expect(runSummary).toHaveBeenCalledExactlyOnceWith('run-211')
  expect(state.openRuns).toEqual([])
})

it('discards a disconnected history window rather than silently skipping intervening runs', async () => {
  const { api, rows } = fixture(10)
  const state = await recentHistory(api, 'project')
  rows.unshift(...Array.from({ length: 75 }, (_, index) => ({ ...rows[0], id: 'new-' + index })))
  const recent = await recentHistory(api, 'project', state)
  expect(recent.runs).toEqual(rows.slice(0, 50))
  expect(recent.hasOlderRuns).toBe(true)
  expect((await olderHistory(api, 'project', recent)).runs).toEqual(rows)
})

it('rejects repeated pages and cross-Target activity', async () => {
  const { api, rows, runs, openRuns } = fixture()
  const state = await recentHistory(api, 'project')
  runs.mockResolvedValueOnce(rows.slice(0, 51))
  await expect(olderHistory(api, 'project', state)).rejects.toThrow('duplicate')
  openRuns.mockResolvedValueOnce([{ ...rows[40], target_id: 'other' }])
  await expect(recentHistory(api, 'project', state)).rejects.toThrow('different Target')
})
