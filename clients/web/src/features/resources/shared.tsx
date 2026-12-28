import type { RunSummary } from '../../generated'
import { Status, shortId, timeAgo, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import './inventory.css'

export function count(n: number, singular: string, plural = singular + 's') {
  return n.toLocaleString() + ' ' + (n === 1 ? singular : plural)
}

export function search(query: string, ...values: string[]) {
  return values.some((s) => s.toLowerCase().includes(query.trim().toLowerCase()))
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
  return (
    <section>
      <h3>
        Run history <span className="inventory-count">{runs.length}</span>
      </h3>
      {!runs.length && <p className="muted">No runs in this scope yet.</p>}
      {runs.map((run) => (
        <div className="inventory-line" key={run.id}>
          <RunLink run={run} />
          <span className="small-text muted">
            {run.finished_jobs}/{run.job_count} jobs finished
          </span>
          <Status status={run.status} />
        </div>
      ))}
    </section>
  )
}
