import { History as HistoryIcon } from 'lucide-react'
import { useResource } from '../api'
import type { PageProps } from '../types'
import { Timestamp, useRefresh } from './Overview'
import { count, projectPath, purposes } from './campaign'
import { Status } from './Status'
import { active, fileUrl, type Run } from './run'
import './history.css'

export function Files({ run, path }: { run: Run; path: string }) {
  if (!run.files.length) return <span className="muted">{active(run) ? 'Pending' : 'No files'}</span>
  return <div className="run-files">{['summary', 'report', 'log'].map(name => {
    const files = run.files.filter(file => file === name + '.md' || file === name + '.html')
    if (!files.length) return null
    const label = name[0].toUpperCase() + name.slice(1)
    return <span key={name}>{label}
      {files.map(file => {
        const html = file.endsWith('.html')
        return run.unavailable?.includes(file) ? <span key={file}>{file} unavailable</span> :
          <a key={file} href={fileUrl(path, file)} aria-label={label + (html ? ' HTML' : ' Markdown')}
            download={!html} target={html ? '_blank' : undefined} rel="noopener noreferrer">{html ? 'HTML' : 'MD'}</a>
      })}
    </span>
  })}</div>
}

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
            <button className="link" onClick={() => navigate('runs', { run: run.id })}>
              {purposes[run.selection.purpose]} · {run.id.slice(0, 8)}
            </button>
            <div className="muted"><Timestamp value={run.created_at} /></div>
          </th>
          <td>{run.trigger}</td>
          <td>{run.selection.targets.join(', ')}</td>
          <td>
            <Status value={run.status} />
            {active(run) && run.progress ? <p>{run.progress.completed} of {run.progress.total} assignments · {run.progress.blocked} blocked</p> :
              run.counts && <>
                <p>{run.counts.passed} of {run.counts.selected} passed · {run.counts.failed} failed</p>
                <p>{count(run.counts.attempts, 'attempt')} · {count(run.counts.required_gaps, 'required gap')}</p>
              </>}
            {run.error && <p>{run.error}</p>}
          </td>
          <td><Files run={run} path={path + '/' + run.id} /></td>
        </tr>)}</tbody>
      </table>
    </div>}
  </div>
}
