import { useEffect, useState } from 'react'
import type { Incident, Job, Run, State, TestCase } from '../../generated'
import { errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'

export type Placement = {
  run: string
  job: Job
  scenario: TestCase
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
    entries.push({
      run: run.id,
      job,
      scenario,
      shared,
      reserved: quarantine || reserved(job),
      quarantine: quarantine ? (incident?.id ?? '') : undefined,
    })
  }
  return entries
}

export function onHost(entries: Placement[], host: string) {
  return entries.filter(({ job }) => job.host === host || job.build_host === host)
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
  const { api, target, runs, latestRun, eventTick, stale } = useWorkspace()
  const [activity, setActivity] = useState<Activity>({ entries: [], loading: true })
  useEffect(() => {
    if (stale || !runs.length) return
    const controller = new AbortController()
    const { signal } = controller
    async function refresh() {
      const incidents = await api.incidents(signal)
      if (incidents.some((i) => i.target_id !== target.id))
        throw new Error('Incident data belongs to another target.')
      // Terminal runs can still own a quarantine. Load only those with open
      // incidents and current work, never the entire run history.
      const ids = new Set(runs.filter((r) => !finished(r.status)).map((r) => r.id))
      if (latestRun?.jobs.some((job) => job.quarantined)) ids.add(latestRun.id)
      for (const i of incidents) {
        if (i.status !== 'resolved' && i.job_id) ids.add(i.run_id)
      }
      const entries: Placement[] = []
      for (const id of ids) {
        if (signal.aborted) return
        const current =
          latestRun?.id === id && runs.find((r) => r.id === id)?.revision === latestRun.revision
            ? latestRun
            : await api.run(id, signal)
        if (current.id !== id || current.target_id !== target.id)
          throw new Error('The returned run does not match this target.')
        entries.push(...placements(current, incidents))
      }
      if (!signal.aborted) setActivity({ entries })
    }
    refresh().catch((error) => {
      if (!signal.aborted) setActivity({ entries: [], error: errorMessage(error) })
    })
    return () => controller.abort()
  }, [api, target.id, runs, latestRun, eventTick, stale])
  if (stale) return { entries: [], error: 'Reconnect to check active reservations.' }
  if (!runs.length) return { entries: [] }
  return activity
}
