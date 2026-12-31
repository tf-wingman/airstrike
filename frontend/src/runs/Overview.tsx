import { useEffect } from 'react'
import { choiceId } from './Cases'
import { count, type Selection } from './campaign'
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

export function SelectionInfo({ selection }: { selection: Selection }) {
  const items = selection.selected
  return <details className="run-selection">
    <summary>{count(new Set(items.map(item => item.case_id)).size, 'case')} · {count(items.length, 'variant')}</summary>
    <ul>{items.map(item => <li key={choiceId(item)}><code>{choiceId(item)}</code></li>)}</ul>
  </details>
}
