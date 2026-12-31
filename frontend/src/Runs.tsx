import { useEffect, useState } from 'react'
import { ChevronRight, History, Play } from 'lucide-react'
import { api, count, type Run, type Detail } from './api'
import { Badge, Operations, Spec } from './ui'

const time = (iso: string) =>
  new Date(iso).toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
    second: '2-digit',
  })
function duration(ms: number) {
  if (ms < 1000) return ms + ' ms'
  if (ms < 60000) return (ms / 1000).toFixed(1) + 's'
  return Math.floor(ms / 60000) + 'm ' + Math.floor((ms % 60000) / 1000) + 's'
}
export function Runs({
  runs,
  current,
  open,
  plan,
}: {
  runs: Run[]
  current: string
  open: (id: string) => void
  plan: () => void
}) {
  return (
    <>
      <div className="line heading">
        <h1>Test runs</h1>
        <button className="primary" disabled={runs.some((r) => !r.finishedAt)} onClick={plan}>
          <Play fill="currentColor" />
          Run tests
        </button>
      </div>
      {!runs.length && (
        <div className="empty">
          <History />
          No runs yet
        </div>
      )}
      {runs.map((run) => {
        const expanded = current === run.id
        const total = new Set(run.results.map((r) => r.key)).size
        const hosts = new Set(run.results.map((r) => r.host)).size
        const done = run.results.filter((r) => r.status !== 'running' && r.status !== 'queued').length
        return (
          <section className="run" key={run.id}>
            <button
              className="run-heading"
              aria-expanded={expanded}
              onClick={() => open(expanded ? '' : run.id)}
            >
              <ChevronRight className="chevron" size={18} />
              <div className="run-title">
                <strong>{time(run.startedAt)}</strong>
                <span>
                  {count(total, 'case')} · {count(hosts, 'host')}
                  {run.finishedAt
                    ? ' · ' + duration(Date.parse(run.finishedAt) - Date.parse(run.startedAt))
                    : ''}
                </span>
              </div>
              <div className="outcomes">
                {run.finishedAt ? (
                  (['failed', 'blocked', 'passed'] as const).map((s) => {
                    const n = run.results.filter((r) => r.status === s).length
                    return n ? (
                      <span key={s} className="result-count">
                        <b>{n}</b>
                        <Badge status={s} />
                      </span>
                    ) : null
                  })
                ) : (
                  <>
                    <Badge status="running" />
                    {done} / {run.results.length}
                  </>
                )}
              </div>
            </button>
            {expanded && <RunResults run={run} />}
          </section>
        )
      })}
    </>
  )
}

function RunResults({ run }: { run: Run }) {
  const [index, setIndex] = useState<number | null>(null)
  const [details, setDetails] = useState<Detail[]>([])
  const [error, setError] = useState(false)
  const status = index === null ? null : run.results[index]?.status
  useEffect(() => {
    if (index === null) return
    let live = true
    setError(false)
    api<Detail[]>('runs/' + run.id)
      .then((d) => {
        if (live) setDetails(d)
      })
      .catch(() => {
        if (live) setError(true)
      })
    return () => {
      live = false
    }
  }, [run.id, index, status])
  return (
    <div className="results">
      <div className="run-grid columns">
        <span>Test case</span>
        <span>Host / Resource</span>
        <span>Result</span>
      </div>
      {run.results.map((c, i) => {
        const d = details[i]
        return (
          <div className="entry" key={i}>
            <button
              className="run-grid"
              aria-expanded={index === i}
              onClick={() => setIndex(i === index ? null : i)}
            >
              <span className="case-name">{c.name}</span>
              <span className="host">
                {c.host}
                <small>{c.resource}</small>
              </span>
              <Badge status={c.status} />
              <ChevronRight className="chevron" size={16} />
            </button>
            {index === i && (
              <div className="inset">
                {error ? (
                  'Could not load evidence. Reopen to retry.'
                ) : !d || d.status !== c.status ? (
                  'Loading evidence…'
                ) : (
                  <>
                    <strong>
                      {d.host.name}
                      {d.durationMs !== null ? ' · ' + duration(d.durationMs) : ''}
                    </strong>
                    <p>{d.summary}</p>
                    {d.test.resource && (
                      <p>
                        {d.test.resource.name} · {d.test.resource.detail}
                      </p>
                    )}
                    {d.test.operations && d.test.operations.length > 1 && (
                      <Operations test={d.test} evidence={d.evidence} />
                    )}
                    {d.evidence && (
                      <details>
                        <summary>Evidence</summary>
                        <pre>{d.evidence}</pre>
                      </details>
                    )}
                    {d.revision && (
                      <p className="revision">
                        Build · <code>{d.revision}</code>
                      </p>
                    )}
                    <details>
                      <summary>Case at launch</summary>
                      <Spec test={d.test} />
                    </details>
                  </>
                )}
              </div>
            )}
          </div>
        )
      })}
    </div>
  )
}
