import { History as HistoryIcon } from 'lucide-react'
import { useResource } from '../api'
import type { PageProps } from '../types'
import { Timestamp, useRefresh } from './Overview'
import { count, projectPath, purposes } from './campaign'
import { Status } from './Status'
import { active, requiredGaps, type Run } from './run'
import { Files } from './Reports'
import './history.css'

export function History({ product, navigate, refreshKey }: PageProps) {
  const path = projectPath(product.id) + '/runs'
  const { data, loading, reload, error } = useResource<Run[]>(path, refreshKey)
  useRefresh(reload, loading ? null : data?.some(active) ? 2_500 : 30_000)

  if (!data && !error) return <p role="status">Loading runs…</p>
  if (!data?.length && !error) return <div className="empty">
    <HistoryIcon size={32} aria-hidden="true" />
    <h2>No runs yet</h2>
    <p className="muted">Choose a build and test variants in New run. Only you or an enabled schedule can start a run.</p>
  </div>

  return <div className="stack">
    {error && <p role="alert" className="error">{error} <button className="link" onClick={reload}>Refresh</button></p>}
    {!!data?.length && <div className="table-wrap run-history">
      <table>
        <thead><tr>
          <th scope="col">Run</th><th scope="col">Started by</th><th scope="col">Targets</th>
          <th scope="col">Progress and results</th><th scope="col">Files</th>
        </tr></thead>
        <tbody>{data.map(run => <tr key={run.id}>
          <th scope="row">
            <button className="link" title={run.id} onClick={() => navigate('runs', { run: run.id })}>
              {purposes[run.selection.purpose]} · {run.id.slice(-8)}
            </button>
            <div className="muted"><Timestamp value={run.created_at} /></div>
          </th>
          <td className="syntax-type">{run.trigger}</td>
          <td className="syntax-string">{run.selection.targets.join(', ')}</td>
          <td>
            <Status value={run.status} />
            {active(run) && run.progress ? <p>{run.progress.completed} of {run.progress.total} assignments · {run.progress.blocked} blocked</p> :
              run.counts && <>
                <p>{run.counts.passed} of {run.counts.selected} passed · {run.counts.failed} failed</p>
                <p>{count(run.counts.attempts, 'attempt')} · {requiredGaps(run.counts)}</p>
              </>}
            {run.error && <p>{run.error}</p>}
          </td>
          <td><Files run={run} path={path + '/' + run.id} /></td>
        </tr>)}</tbody>
      </table>
    </div>}
  </div>
}
