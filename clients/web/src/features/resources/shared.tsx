import { useEffect, useState } from 'react'
import { ChevronDown, ChevronLeft, ChevronRight } from 'lucide-react'
import type { Origin, Run, RunSummary } from '../../generated'
import { HistoryControl } from '../../shell/HistoryControl'
import {
  IconButton,
  Notice,
  Status,
  errorMessage,
  humanize,
  shortId,
  timeAgo,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { sliceLabel } from '../execution/summary'
import './inventory.css'

export function useAccessReasons() {
  const { target, canWrite, isOwner, stale } = useWorkspace()
  const unavailable = stale
    ? 'Reconnect to make changes.'
    : target.archived
      ? 'Restore this archived target to make changes.'
      : undefined
  return {
    operatorReason: unavailable ?? (!canWrite ? 'Operator access required.' : undefined),
    ownerReason:
      unavailable ??
      (!isOwner || !canWrite ? 'Only target owners can edit the inventory.' : undefined),
  }
}

export function count(n: number, singular: string, plural = singular + 's') {
  return n.toLocaleString() + ' ' + (n === 1 ? singular : plural)
}

export function OriginLabel({ origin }: { origin?: Origin }) {
  if (!origin || origin === 'manual') return null
  return (
    <span className="inventory-count">
      <span aria-hidden> · </span>
      <span className="sr-only">Origin </span>
      {humanize(origin)}
    </span>
  )
}

export function search(query: string, ...values: string[]) {
  const lower = query.trim().toLowerCase()
  return !lower || values.some((s) => s.toLowerCase().includes(lower))
}

export function usePage<T>(rows: T[], label: string, size: number, filter = '') {
  const [cursor, setCursor] = useState({ start: 0, filter })
  const last = Math.max(0, Math.ceil(rows.length / size) - 1) * size
  const start = cursor.filter === filter ? Math.min(cursor.start, last) : 0
  const visible = rows.slice(start, start + size)
  const controls = rows.length > size && (
    <div className="row inventory-pager">
      <span className="small-text muted" aria-live="polite">
        {label} {start + 1}–{start + visible.length} of {rows.length}
      </span>
      <IconButton
        small
        icon={ChevronLeft}
        label={'Previous ' + label.toLowerCase()}
        disabled={!start}
        onClick={() => setCursor({ start: start - size, filter })}
      />
      <IconButton
        small
        icon={ChevronRight}
        label={'Next ' + label.toLowerCase()}
        disabled={start === last}
        onClick={() => setCursor({ start: start + size, filter })}
      />
    </div>
  )
  return { visible, controls, start }
}

export function RunLink({ run }: { run: RunSummary }) {
  const { navigate } = useWorkspace()
  return (
    <button
      className="inventory-link"
      onClick={() => navigate('runs', run.id)}
      title={timestamp(run.created_at)}
    >
      <span className="mono">{shortId(run.id)}</span> · {timeAgo(run.created_at)}
      {run.scope?.slice && ' · ' + sliceLabel(run.scope.slice)}
    </button>
  )
}

function HistoricalJobs({ summary, host }: { summary: RunSummary; host?: string }) {
  const { api, latestRun, target, navigate } = useWorkspace()
  const [result, setResult] = useState<Run>()
  const [error, setError] = useState('')
  const recent =
    latestRun?.id === summary.id && latestRun.revision === summary.revision ? latestRun : undefined
  useEffect(() => {
    if (recent) return
    const controller = new AbortController()
    api
      .run(summary.id, controller.signal)
      .then((run) => {
        if (controller.signal.aborted) return
        if (run.id !== summary.id || run.target_id !== target.id) {
          setError('The requested run does not match this target.')
        } else setResult(run)
      })
      .catch((err) => {
        if (!controller.signal.aborted) setError(errorMessage(err))
      })
    return () => controller.abort()
  }, [api, summary.id, target.id, recent])

  const run = recent ?? result
  const jobs =
    run?.jobs.filter(
      (job) =>
        !host ||
        host === job.host ||
        host === job.build_host ||
        (!job.host && run.plan.scope.host === host),
    ) ?? []
  const page = usePage(jobs, 'Jobs', 12)
  if (error) return <Notice tone="warning">{error}</Notice>
  if (!run)
    return (
      <p className="muted" role="status">
        Loading jobs…
      </p>
    )
  const cases = new Map(run.plan.definition.cases.map((c) => [c.key, c.name || c.key]))
  const keys = new Map(run.plan.assignments.map((a) => [a.key, a.case]))
  return (
    <div className="inventory-history-jobs">
      {!jobs.length && <p className="muted">No assigned jobs in this scope.</p>}
      {page.visible.map((job) => {
        const key = keys.get(job.assignment_key)
        return (
          <div key={job.id} className="inventory-line">
            <button className="inventory-link" onClick={() => navigate('runs', run.id, job.id)}>
              {(key && cases.get(key)) || key || job.assignment_key}
              <span className="inventory-caption">
                <code>{shortId(job.id)}</code>
                {job.host && ' · Test ' + job.host}
                {!job.host && run.plan.scope.host && ' · Pinned to ' + run.plan.scope.host}
                {job.build_host && ' · Build ' + job.build_host}
              </span>
            </button>
            <Status status={job.status} />
          </div>
        )
      })}
      {page.controls}
    </div>
  )
}

export function RunHistory({ runs, host }: { runs: RunSummary[]; host?: string }) {
  const { hasOlderRuns } = useWorkspace()
  const page = usePage(runs, 'Runs', 12)
  const [expanded, setExpanded] = useState('')
  return (
    <section>
      <h3>
        Run history{' '}
        <span className="inventory-count">
          {runs.length}
          {hasOlderRuns && ' recent'}
        </span>
      </h3>
      <HistoryControl />
      {!runs.length && (
        <p className="muted">
          {hasOlderRuns
            ? 'No recent run for this ' + (host ? 'host' : 'campaign') + '.'
            : 'No runs in this scope yet.'}
        </p>
      )}
      {page.visible.map((run) => (
        <div className="inventory-line" key={run.id}>
          <RunLink run={run} />
          <span className="small-text muted">
            {run.finished_jobs}/{run.job_count} jobs finished
          </span>
          <Status status={run.status} />
          <IconButton
            small
            icon={expanded === run.id ? ChevronDown : ChevronRight}
            aria-expanded={expanded === run.id}
            label={(expanded === run.id ? 'Hide' : 'Show') + ' jobs for ' + shortId(run.id)}
            onClick={() => setExpanded(expanded === run.id ? '' : run.id)}
          />
          {expanded === run.id && <HistoricalJobs key={run.revision} summary={run} host={host} />}
        </div>
      ))}
      {page.controls}
    </section>
  )
}
