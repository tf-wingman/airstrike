import { useEffect, useState } from 'react'
import { ApiError, type Api, type TargetApi } from '../api'
import type { Binding, Run, TargetDetail } from '../generated'
import { errorMessage } from '../ui/format'
import { olderHistory, recentHistory, type History } from './history'

export type Snapshot = History & {
  snapshot: TargetDetail
  bindings: Binding[]
  latestRun: Run | null
}

type State = {
  data?: Snapshot
  error: string
  eventTick: number
  loadingOlder: boolean
  olderError: string
}

const initial: State = { error: '', eventTick: 0, loadingOlder: false, olderError: '' }

function accessLost(reason: unknown) {
  return reason instanceof ApiError && [401, 403, 404].includes(reason.status)
}

// The list is ordered by creation. Keep one full run in memory. Historical
// views request their own immutable records only as the user opens them.
async function load(api: TargetApi, targetId: string, previous?: Snapshot): Promise<Snapshot> {
  const [snapshot, bindings, history] = await Promise.all([
    api.detail(),
    api.bindings(),
    recentHistory(api, targetId, previous),
  ])
  const last = history.runs[0]
  const unchanged =
    last && last.id === previous?.latestRun?.id && last.revision === previous.latestRun.revision
  const latestRun = unchanged ? previous.latestRun : last ? await api.run(last.id) : null
  if (latestRun && (latestRun.target_id !== targetId || latestRun.id !== last.id)) {
    throw new ApiError('Received a run for a different Target.', 'target_mismatch', 403)
  }
  return { snapshot, bindings, ...history, latestRun }
}

export function monitor(api: Api, targetId: string, update: (state: State) => void) {
  const controller = new AbortController()
  const { signal } = controller
  const target = api.target(targetId, signal)
  const referenceWatchers = new Set<(runs: Set<string>) => void>()
  let state = initial
  let cursor: number | undefined
  let wait = 20_000
  let timer: ReturnType<typeof setTimeout> | undefined
  let active: Promise<void> | undefined
  let requested = false

  async function append() {
    try {
      if (!state.data) return
      const history = await olderHistory(target, targetId, state.data)
      if (state.data && !signal.aborted) state = { ...state, data: { ...state.data, ...history } }
    } catch (reason) {
      if (accessLost(reason)) failed(reason)
      else state = { ...state, olderError: errorMessage(reason) }
    } finally {
      state = { ...state, loadingOlder: false }
      if (!signal.aborted) update(state)
    }
  }

  const failed = (reason: unknown) => {
    if (signal.aborted) return
    state = {
      ...state,
      error: errorMessage(reason),
      data: accessLost(reason) ? undefined : state.data,
    }
    update(state)
  }

  // Fold bursts of notifications into a single follow-up. A command ACK
  // received during a read still gets a read that starts after the ACK.
  async function reload() {
    do {
      if (state.loadingOlder) {
        await append()
        continue
      }
      requested = false
      try {
        // Capture the cursor before the first snapshot so changes made during
        // that read are observed without replaying the Target's event history.
        if (cursor === undefined) {
          const tail = await target.events({ tail: true })
          if (signal.aborted) return
          const start = Number(tail.next)
          if (!Number.isSafeInteger(start) || start < 0 || tail.more)
            throw new Error('The server returned an invalid event cursor.')
          cursor = start
        }
        const data = await load(target, targetId, state.data)
        if (signal.aborted) return
        if (data.snapshot.target.id !== targetId) {
          throw new ApiError('Received a different Target.', 'target_mismatch', 403)
        }
        state = { ...state, data, error: '', eventTick: state.eventTick + 1 }
        update(state)
      } catch (reason) {
        failed(reason)
      }
    } while ((requested || state.loadingOlder) && !signal.aborted)
  }

  function drain() {
    active ??= reload().finally(() => {
      active = undefined
    })
    return active
  }

  function refresh() {
    if (signal.aborted) return Promise.resolve()
    requested = true
    return drain()
  }

  function loadOlderRuns() {
    if (signal.aborted || !state.data?.hasOlderRuns || state.loadingOlder || state.error)
      return Promise.resolve()
    state = { ...state, loadingOlder: true, olderError: '' }
    update(state)
    return drain()
  }

  async function poll() {
    if (cursor === undefined) {
      timer = setTimeout(() => {
        void refresh().then(() => {
          if (!signal.aborted) void poll()
        })
      }, 4_000)
      return
    }
    const started = Date.now()
    let delay = 0
    try {
      const page = await target.events({ after: cursor, limit: 1000, wait_ms: wait })
      if (signal.aborted) return
      const next = Number(page.next)
      if (!Number.isSafeInteger(next) || next < cursor || (page.more && next === cursor)) {
        throw new Error('The event cursor is invalid. Reopen this Target to reconnect.')
      }
      const changed = next > cursor
      cursor = next
      wait = page.more ? 0 : 20_000
      if (changed && referenceWatchers.size) {
        const touched = new Set<string>()
        for (const entry of page.entries) {
          if (entry.kind === 'judge_reference.recorded' && entry.run_id) touched.add(entry.run_id)
        }
        for (const notify of referenceWatchers) notify(touched)
      }
      if ((changed && !page.more) || state.error) await refresh()
      // Bound traffic when an intermediary answers a long poll immediately.
      delay = page.more ? 0 : Math.max(0, 600 - (Date.now() - started))
    } catch (reason) {
      failed(reason)
      wait = 0
    }
    if (signal.aborted) return
    if (state.error) delay = 4_000
    timer = setTimeout(poll, delay)
  }

  void refresh().then(() => {
    if (!signal.aborted) void poll()
  })
  return {
    api: target,
    refresh,
    loadOlderRuns,
    watchReferences(id: string, reload: () => void) {
      const notify = (runs: Set<string>) => {
        if (runs.has(id)) reload()
      }
      referenceWatchers.add(notify)
      return () => {
        referenceWatchers.delete(notify)
      }
    },
    close() {
      referenceWatchers.clear()
      controller.abort()
      clearTimeout(timer)
    },
  }
}

export function useTargetMonitor(api: Api, targetId: string) {
  const [state, setState] = useState(initial)
  const [feed, setFeed] = useState<ReturnType<typeof monitor>>()
  useEffect(() => {
    setState(initial)
    const next = monitor(api, targetId, setState)
    setFeed(next)
    const reconcile = () => {
      if (!document.hidden) void next.refresh()
    }
    window.addEventListener('online', reconcile)
    document.addEventListener('visibilitychange', reconcile)
    return () => {
      next.close()
      window.removeEventListener('online', reconcile)
      document.removeEventListener('visibilitychange', reconcile)
    }
  }, [api, targetId])
  return { ...state, feed }
}
