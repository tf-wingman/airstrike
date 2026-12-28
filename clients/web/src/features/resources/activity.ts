import { useEffect, useRef, useState } from 'react'
import type { Incident, Job, Run, State, TestCase } from '../../generated'
import { errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'

export type Placement = {
  run: string
  pinned: string
  job: Pick<Job, 'id' | 'host' | 'build_host' | 'status' | 'reason'>
  scenario: Pick<TestCase, 'key' | 'name' | 'claims' | 'exclusive'>
  shared: Set<string>
  reserved: boolean
  quarantine?: string
}

export type Activity = {
  entries: Placement[]
  error?: string
  loading?: boolean
}

const finished = (state: State) => ['aborted', 'finished', 'blocked', 'error'].includes(state)

// Mirror Executor placement for display. A job-level stop (held) is distinct
// from a lease. A paused attempt retains its reservation until it terminates.
function reserved(job: Job) {
  return (
    ['running', 'stopping', 'aborting'].includes(job.status) ||
    job.trials.some((t) => {
      const attempt = t.attempts.at(-1)
      return attempt && !finished(attempt.status)
    })
  )
}

export function placements(run: Run, incidents: Incident[]) {
  const shared = new Set(run.plan.definition.resources.map((r) => r.key))
  const cases = new Map(run.plan.definition.cases.map((c) => [c.key, c]))
  const assignments = new Map(run.plan.assignments.map((a) => [a.key, a.case]))
  const entries: Placement[] = []
  for (const job of run.jobs) {
    const incident = job.quarantined
      ? incidents.find((i) => i.run_id === run.id && i.job_id === job.id)
      : undefined
    const quarantine = job.quarantined && incident?.status !== 'resolved'
    if (finished(job.status) && !quarantine) continue
    const scenario = cases.get(assignments.get(job.assignment_key) ?? '')
    if (!scenario) throw new Error('The run is missing a case for an assigned job.')
    const { id, host, build_host, status, reason } = job
    const { key, name, claims, exclusive } = scenario
    entries.push({
      run: run.id,
      pinned: host ? '' : run.plan.scope.host,
      job: { id, host, build_host, status, reason },
      scenario: { key, name, claims, exclusive },
      shared,
      reserved: quarantine || reserved(job),
      quarantine: quarantine ? (incident?.id ?? '') : undefined,
    })
  }
  return entries
}

export function onHost(entries: Placement[], host: string) {
  return entries.filter(
    ({ job, pinned }) => job.host === host || job.build_host === host || pinned === host,
  )
}

export function claiming(entries: Placement[], key: string, host?: string) {
  return entries.filter(
    ({ scenario, job, shared }) =>
      Object.hasOwn(scenario.claims, key) &&
      (host ? job.host === host && !shared.has(key) : shared.has(key)),
  )
}

// Aggregate a shared resource exactly once, even when several hosts link to it.
export function capacity(entries: Placement[], total: number, key?: string) {
  const held = entries.filter((entry) => entry.reserved)
  const used = held.reduce((n, entry) => n + (key ? entry.scenario.claims[key] : 1), 0)
  const quarantined = held.some((entry) => entry.quarantine !== undefined)
  const exclusive = held.some((entry) => entry.scenario.exclusive)
  const free = quarantined || exclusive ? 0 : Math.max(0, total - used)
  return { used, free, quarantined, exclusive }
}

export function useActivity(): Activity {
  const { api, target, runs, openRuns, hasOlderRuns, latestRun, eventTick, stale } = useWorkspace()
  const active = openRuns ?? runs
  const empty = !hasOlderRuns && !runs.length && !active.length
  // Hide obsolete free counts as soon as an open run changes, while
  // preserving the displayed projection across unrelated history updates.
  const version = active.map((r) => r.id + '/' + r.revision).join(',')
  const [activity, setActivity] = useState<Activity & { version: string }>()
  // Retain only the placement projection. Updates to other runs should not
  // download an unchanged run's logs and evidence again.
  const cache = useRef(
    new Map<
      string,
      { revision: number; terminal: boolean; tickets: string; entries: Placement[] }
    >(),
  )
  useEffect(() => {
    if (stale || empty) {
      cache.current.clear()
      setActivity(undefined)
      return
    }
    const controller = new AbortController()
    const { signal } = controller
    async function refresh() {
      const incidents = await api.incidents(signal)
      if (signal.aborted) return
      if (incidents.some((i) => i.target_id !== target.id))
        throw new Error('Incident data belongs to another target.')
      // A stopped job may still hold a lease long after its run leaves the
      // recent history. Terminal runs can also own unresolved quarantines.
      const ids = new Set(active.filter((r) => !finished(r.status)).map((r) => r.id))
      const revisions = new Map(active.map((r) => [r.id, r.revision]))
      const grouped = new Map<string, Incident[]>()
      if (latestRun?.jobs.some((job) => job.quarantined)) {
        ids.add(latestRun.id)
        if (!revisions.has(latestRun.id)) revisions.set(latestRun.id, latestRun.revision)
      }
      for (const i of incidents) {
        if (!grouped.has(i.run_id)) grouped.set(i.run_id, [])
        grouped.get(i.run_id)?.push(i)
        if (i.status !== 'resolved' && i.job_id) ids.add(i.run_id)
      }
      for (const id of cache.current.keys()) {
        if (!ids.has(id)) cache.current.delete(id)
      }
      const entries: Placement[] = []
      for (const id of ids) {
        if (signal.aborted) return
        const related = grouped.get(id) ?? []
        const tickets = related.map((i) => i.id + '/' + i.revision).join(',')
        const revision = revisions.get(id)
        const cached = cache.current.get(id)
        // A terminal run outside the open set is immutable. Its incident
        // revision still changes when the owner releases the quarantine.
        if (
          cached &&
          (cached.revision === revision || (revision === undefined && cached.terminal)) &&
          cached.tickets === tickets
        ) {
          entries.push(...cached.entries)
          continue
        }
        const current =
          latestRun?.id === id && revision === latestRun.revision
            ? latestRun
            : await api.run(id, signal)
        if (signal.aborted) return
        if (current.id !== id || current.target_id !== target.id)
          throw new Error('The returned run does not match this target.')
        const visible = placements(current, related)
        cache.current.set(id, {
          revision: current.revision,
          terminal: finished(current.status),
          tickets,
          entries: visible,
        })
        entries.push(...visible)
      }
      if (!signal.aborted) setActivity({ version, entries })
    }
    refresh().catch((error) => {
      if (!signal.aborted) setActivity({ version, entries: [], error: errorMessage(error) })
    })
    return () => controller.abort()
  }, [api, target.id, active, version, empty, latestRun, eventTick, stale])
  if (stale) return { entries: [], error: 'Reconnect to check active reservations.' }
  if (empty) return { entries: [] }
  return activity?.version === version ? activity : { entries: [], loading: true }
}
