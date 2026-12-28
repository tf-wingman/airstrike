import { useState } from 'react'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import type { RunSummary } from '../../generated'
import { IconButton, Status, shortId, timeAgo, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import './inventory.css'

export function count(n: number, singular: string, plural = singular + 's') {
  return n.toLocaleString() + ' ' + (n === 1 ? singular : plural)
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
    </button>
  )
}

export function RunHistory({ runs }: { runs: RunSummary[] }) {
  const page = usePage(runs, 'Runs', 12)
  return (
    <section>
      <h3>
        Run history <span className="inventory-count">{runs.length}</span>
      </h3>
      {!runs.length && <p className="muted">No runs in this scope yet.</p>}
      {page.visible.map((run) => (
        <div className="inventory-line" key={run.id}>
          <RunLink run={run} />
          <span className="small-text muted">
            {run.finished_jobs}/{run.job_count} jobs finished
          </span>
          <Status status={run.status} />
        </div>
      ))}
      {page.controls}
    </section>
  )
}
