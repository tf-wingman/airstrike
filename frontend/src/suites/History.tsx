import { useState } from 'react'
import { useResource } from '../api'
import { isRawNumber, parseJson } from '../json'
import { JsonLiteral } from '../theme/JsonLiteral'
import { FilePreview, type AssetFile } from './Sheet'
import type { Value, Values } from './records'
import { entry, literal } from './variants'

interface Revision {
  revision: string
  author: string
  message: string
  time: string
}

interface Change {
  path: string[]
  before?: Value
  after?: Value
}

function isObject(value: Value | undefined): value is Values {
  return value !== undefined && value !== null && typeof value === 'object' && !Array.isArray(value) && !isRawNumber(value)
}

function identified(value: Value | undefined): value is (Values & { id: string })[] {
  return Array.isArray(value) && value.every((item): item is Values & { id: string } => isObject(item) && typeof item.id === 'string')
    && new Set(value.map(item => item.id)).size === value.length
}

// Stable IDs keep an inserted variant from making all later rows look edited.
// Untagged lists (including procedure steps) retain their order as one value.
export function changes(before: Value | undefined, after: Value | undefined, path: string[] = []): Change[] {
  if (before === after) return []
  if (isObject(before) && isObject(after)) {
    const keys = new Set([...Object.keys(before), ...Object.keys(after)])
    return [...keys].flatMap(key => changes(entry(before, key), entry(after, key), [...path, key]))
  }
  if (identified(before) && identified(after) && ['variants', 'steps', 'checks'].includes(path.at(-1) ?? '')) {
    const map = (items: (Values & { id: string })[]) => Object.fromEntries(items.map(item => [item.id, item]))
    return [
      ...changes(before.map(item => item.id), after.map(item => item.id), [...path, 'Order']),
      ...changes(map(before), map(after), path)
    ]
  }
  return literal(before) === literal(after) ? [] : [{ path, before, after }]
}

export function Diff({ before, after }: { before: string, after: string }) {
  let rows: Change[]
  try {
    rows = changes(parseJson(before, 'document') as Value, parseJson(after, 'document') as Value)
  } catch (error) {
    return <p className="error" role="alert">{error instanceof RangeError
      ? error.message : 'Cannot compare a revision with invalid JSON.'}</p>
  }
  return rows.length > 0 ? <div className="table-wrap suite-diff">
    <table aria-label="Changed fields">
      <thead><tr><th>Field</th><th>Before</th><th>After</th></tr></thead>
      <tbody>{rows.map((row, i) => <tr key={i}>
        <th scope="row">{row.path.join(' / ')}</th>
        <td><JsonLiteral>{literal(row.before)}</JsonLiteral></td>
        <td><JsonLiteral>{literal(row.after)}</JsonLiteral></td>
      </tr>)}</tbody>
    </table>
  </div> : <p>No field changes.</p>
}

interface Props {
  endpoint: string
  path: string
  revision: string
  references?: string[]
  open: (revision: string) => void
}

export function History({ endpoint, path: primary, revision, references = [], open }: Props) {
  const [path, setPath] = useState(primary)
  const history = useResource<Revision[]>(endpoint + '/history?' + new URLSearchParams({ path, revision }))
  const [compare, setCompare] = useState('')
  const prior = compare || history.data?.[1]?.revision
  const asset = (sha: string) => endpoint + '/assets?' + new URLSearchParams({ path, revision: sha })
  const before = useResource<AssetFile>(prior ? asset(prior) : null)
  const current = useResource<AssetFile>(prior ? asset(revision) : null)
  const error = history.error || before.error || current.error
  const loading = history.loading || before.loading || current.loading
  return <section className="stack">
    <h2>Revision history</h2>
    {references.length > 0 && <label className="field">Design file
      <select value={path} onChange={event => {
        setPath(event.target.value)
        setCompare('')
      }}>
        {[primary, ...references].map(file => <option key={file} value={file}>{file}</option>)}
      </select>
    </label>}
    {error && <p role="alert" className="error">{error}</p>}
    {loading && <p role="status">Loading history…</p>}
    {history.data?.length === 0 && <p>No history available.</p>}
    {history.data?.length === 1 && <p>This is the first revision.</p>}
    {history.data && history.data.length > 1 && <>
      <label className="field">Compare the displayed revision with
        <select value={prior} onChange={event => setCompare(event.target.value)}>
          {history.data.slice(1).map(item => <option key={item.revision} value={item.revision}>
            {item.revision.slice(0, 10)} · {item.message}
          </option>)}
        </select>
      </label>
      {before.data && current.data && <Diff before={before.data.content} after={current.data.content}/>}
    </>}
    {!!history.data?.length && <div className="table-wrap">
      <table aria-label="Record history">
        <thead><tr><th>Test commit</th><th>Reason</th><th>Author</th><th>Time</th></tr></thead>
        <tbody>{history.data.map((item, index) => <tr key={item.revision}>
          <th scope="row">
            {path === primary ? <button className="link mono" title={item.revision} onClick={() => open(item.revision)}>
              {item.revision.slice(0, 10)}
            </button> : <FilePreview endpoint={endpoint} path={path} revision={item.revision} label={item.revision.slice(0, 10)}/>}
            {index === 0 && ' · Displayed'}
          </th>
          <td>{item.message}</td>
          <td>{item.author}</td>
          <td><time dateTime={item.time}>{new Date(item.time).toLocaleString()}</time></td>
        </tr>)}</tbody>
      </table>
    </div>}
  </section>
}
