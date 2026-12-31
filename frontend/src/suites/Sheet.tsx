import { Fragment, useState, type ReactNode } from 'react'
import { useResource } from '../api'
import { JsonLiteral } from '../theme/JsonLiteral'
import type { Values } from './records'
import { literal } from './variants'
import './sheet.css'

export function methodName(id: string) {
  return id === 'cli' ? 'CLI' : id.charAt(0).toUpperCase() + id.slice(1).replaceAll('_', ' ')
}

export function Facts({ rows }: { rows: [string, ReactNode][] }) {
  return <dl className="suite-facts">
    {rows.map(([label, content]) => content !== undefined && content !== null && content !== '' && content !== false &&
      <Fragment key={label}><dt>{label}</dt><dd>{content}</dd></Fragment>)}
  </dl>
}

export function ValuesList({ values }: { values: Values }) {
  return <Facts rows={Object.entries(values).map(([name, value]) => [name, <JsonLiteral>{literal(value)}</JsonLiteral>])}/>
}

export interface AssetFile {
  path: string
  revision: string
  content: string
}

export function FilePreview({ endpoint, path, revision, label }: {
  endpoint: string, path: string, revision: string, label?: string
}) {
  const [open, setOpen] = useState(false)
  const file = useResource<AssetFile>(open ? endpoint + '/assets?' + new URLSearchParams({ path, revision }) : null)
  return <details className="suite-file" onToggle={event => setOpen(event.currentTarget.open)}>
    <summary>{label || path}</summary>
    {file.error && <p className="error" role="alert">{file.error}</p>}
    {file.loading && <p role="status">Opening file…</p>}
    {file.data && <pre className="panel" tabIndex={0}>{file.data.content}</pre>}
  </details>
}
