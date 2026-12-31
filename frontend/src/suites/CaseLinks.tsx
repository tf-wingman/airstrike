import { Check, CircleDashed, X } from 'lucide-react'
import { useResource } from '../api'
import type { Navigate, Params } from '../types'
import { implementation, type CaseRecord, type CaseResult, type Tree } from './records'
import { Facts, FilePreview } from './Sheet'

export function Outcome({ outcome }: { outcome: string }) {
  const icon = outcome === 'passed' ? <Check color="var(--pass)"/>
    : outcome === 'failed' ? <X color="var(--fail)"/> : <CircleDashed/>
  return <span className="row">{icon}{outcome.charAt(0).toUpperCase() + outcome.slice(1)}</span>
}

export function CaseLinks({ endpoint, tree, record, navigate, refreshKey }: {
  endpoint: string, tree: Tree, record: CaseRecord, navigate: Navigate, refreshKey: number
}) {
  const data = implementation(record, tree)
  const query = new URLSearchParams({ case_id: record.id, revision: String(record.revision) })
  const results = useResource<CaseResult[]>(endpoint + '/case-results?' + query, refreshKey)
  const sources = tree.files.filter(file => file.startsWith('tests/'))
  const latest = results.data?.filter(r => r.case_id === record.id && r.revision === record.revision)

  function openRun(result: CaseResult) {
    const params: Params = {
      run: result.run_id, case_id: record.id, variant: result.variant_id, target: result.target
    }
    if (result.attempt) params.attempt = String(result.attempt)
    navigate('runs', params)
  }

  return <div className="suite-sheet">
    <section className="stack">
      <h2>Implementation</h2>
      <p>Test snapshot <code title={tree.revision}>{tree.revision.slice(0, 10)}</code> · {data.total
        ? data.linked + ' of ' + data.total + ' automated checks linked across all variants.'
        : data.variants.length ? 'No automated checks.' : 'No planned variants.'}</p>
      {!!data.manual.length && <Facts rows={data.manual.map(c =>
        [c.id, 'Manual · ' + (c.manual_by || 'Missing reviewer')])}/>}
      {!!data.total && <div className="table-wrap">
        <table aria-label="Implementation by variant">
          <thead><tr><th>Variant</th><th>Native tests and checks</th></tr></thead>
          <tbody>{data.variants.map(v => <tr key={v.id}>
            <th scope="row"><code>{v.id}</code></th>
            <td><div className="stack">
              {v.missing.length > 0 && <p>Unlinked checks · {v.missing.map(c => c.id).join(', ')}</p>}
              {v.matches.map((binding, index) => {
                const profile = tree.profiles.find(p => p.id === binding.profile_id)
                const path = sources.find(file => binding.native_id.split('::')[0] === file ||
                  binding.native_id.includes(file + ':'))
                return <Facts key={index} rows={[
                  ['Profile', profile ? profile.id + ' · ' + profile.runner : 'Unavailable · ' + binding.profile_id],
                  ['Native test', <code>{binding.native_id}</code>],
                  ['Checks', binding.check_ids.join(', ') || 'No linked checks'],
                  ['Targets', profile?.targets.join(', ')],
                  ['Source', path && <FilePreview endpoint={endpoint} path={path} revision={tree.revision}/>]
                ]}/>
              })}
            </div></td>
          </tr>)}</tbody>
        </table>
      </div>}
    </section>
    <section className="stack">
      <div className="row">
        <h2>Execution</h2>
        <button className="small" onClick={results.reload} disabled={results.loading}>Refresh</button>
      </div>
      {results.error && <p className="error" role="alert">{results.error}</p>}
      {results.loading && <p role="status">Loading outcomes…</p>}
      {latest?.length === 0 && <p>No recorded results for revision {record.revision}.</p>}
      {!!latest?.length && <>
        <p className="muted">Latest result for each variant and target at revision {record.revision}.</p>
        <div className="table-wrap">
          <table aria-label="Latest results">
            <thead><tr><th>Variant</th><th>Target</th><th>Outcome</th><th>Attempt</th><th>Run</th></tr></thead>
            <tbody>{latest.map(result => <tr key={JSON.stringify([result.variant_id, result.target])}>
              <th scope="row">{result.variant_id}</th>
              <td>{result.target || 'No matching target'}</td>
              <td><Outcome outcome={result.outcome}/></td>
              <td>{result.attempt || 'None'}</td>
              <td>
                <button className="link" onClick={() => openRun(result)}>
                  <time dateTime={result.created_at}>{new Date(result.created_at).toLocaleString()}</time>
                </button>
                <div className="mono muted" title={result.test_revision}>{result.test_revision.slice(0, 10)}</div>
              </td>
            </tr>)}</tbody>
          </table>
        </div>
      </>}
    </section>
  </div>
}
