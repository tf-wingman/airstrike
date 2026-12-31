import { useEffect, useState } from 'react'
import { pageRows, Paging } from '../Paging'
import { choiceId } from './Cases'
import { count, isProcedure, type Selection } from './campaign'
import './overview.css'

export function useRefresh(reload: () => void, delay: number | null) {
  useEffect(() => {
    if (!delay) return
    const timer = window.setTimeout(reload, delay)
    return () => window.clearTimeout(timer)
  }, [reload, delay])
}

export function Timestamp({ value, zone }: { value: string; zone?: string }) {
  const date = new Date(value)
  let label = value
  try {
    label = date.toLocaleString(undefined, {
      timeZone: zone, year: 'numeric', month: 'short', day: 'numeric',
      hour: '2-digit', minute: '2-digit', timeZoneName: 'short',
    })
  } catch {
    // An older browser may not recognize a zone that the server supports.
  }
  return <time dateTime={value} title={value}>{label}</time>
}

export function SelectionInfo({ selection, sources }: { selection: Selection; sources?: Record<string, string> }) {
  const [open, setOpen] = useState(false)
  const [page, setPage] = useState(0)
  const items = selection.selected
  const range = pageRows(items, page)
  const ordinary = items.filter(item => !isProcedure(item.case_id))
  const procedures = items.length - ordinary.length
  return <details className="run-selection" onToggle={event => setOpen(event.currentTarget.open)}>
    <summary>
      {count(new Set(ordinary.map(item => item.case_id)).size, 'case')} · {count(ordinary.length, 'case variant')}
      {procedures > 0 && ' · ' + count(procedures, 'procedure')}
    </summary>
    {open && <>
      <Paging label="selected tests" page={range} onChange={setPage} />
      <ul key={range.index}>{range.rows.map(item => <li key={choiceId(item)}>{isProcedure(item.case_id)
        ? <>Procedure · <code>{sources?.[item.case_id] || item.case_id}</code></>
        : <code>{choiceId(item)}</code>}</li>)}</ul>
    </>}
  </details>
}
