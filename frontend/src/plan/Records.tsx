import { ChevronDown, ChevronLeft, ChevronRight, Search } from 'lucide-react'
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import './records.css'

export type Review = {
  selected?: string
  select: (id?: string) => void
  filters: Record<string, string>
  setFilters: (filters: Record<string, string>) => void
}

interface ListProps<T> {
  review: Review
  name: string
  rows: readonly T[]
  id: (row: T) => string
  title: (row: T) => string
  summary?: (row: T) => ReactNode
  category?: (row: T) => string
  groupLabel?: string
  details: (row: T) => ReactNode
  empty?: string
}

const pageSize = 30

function hasValue(value: unknown, query: string): boolean {
  if (value == null) return false
  if (typeof value === 'object') return Object.values(value).some(part => hasValue(part, query))
  return String(value).toLowerCase().includes(query)
}

/** Keep the visible record and its Coordinator reference on the same stable ID. */
export function Records<T>({ review, name, rows, id, title, summary, category, groupLabel, details, empty }: ListProps<T>) {
  const listId = useId()
  const active = useRef<HTMLButtonElement>(null)
  const first = useRef<HTMLButtonElement>(null)
  const [page, setPage] = useState(0)
  const { search = '', group = '' } = review.filters
  const query = search.trim().toLowerCase()
  const groups = category && [...new Set(rows.map(category))].sort()
  const matches = useMemo(() => {
    if (!query && !group) return rows
    return rows.filter(row => (!group || category?.(row) === group)
      && (!query || hasValue(row, query) || hasValue(category?.(row), query)))
  }, [rows, category, group, query])
  const selected = review.selected ? matches.findIndex(row => id(row) === review.selected) : -1
  const pages = Math.ceil(matches.length / pageSize)
  const current = selected < 0 ? Math.max(0, Math.min(page, pages - 1)) : Math.floor(selected / pageSize)
  const start = current * pageSize

  useEffect(() => {
    const row = active.current
    if (!row) return
    const workspace = row.closest('main')
    // A delayed response must not take focus away from a chat message.
    if (workspace && document.activeElement !== document.body && !workspace.contains(document.activeElement)) return
    const bounds = row.getBoundingClientRect()
    const viewport = workspace?.getBoundingClientRect()
    const top = workspace?.querySelector('.plan-page > .tabs')?.getBoundingClientRect().bottom
    row.focus({ preventScroll: true })
    if (bounds.top < Math.max(top ?? 0, viewport?.top ?? 0) || bounds.bottom > (viewport?.bottom ?? innerHeight) - 120) {
      row.scrollIntoView?.({ block: 'start' })
    }
  }, [review.selected, selected])

  function change(page: number, filters = review.filters) {
    if (review.selected) review.select()
    setPage(page)
    review.setFilters(filters)
  }

  function paginate(page: number) {
    change(page)
    requestAnimationFrame(() => {
      first.current?.focus({ preventScroll: true })
      first.current?.scrollIntoView?.({ block: 'start' })
    })
  }

  return (
    <div className="plan-records">
      <div className="plan-search">
        <label>
          <Search aria-hidden />
          <input type="search" aria-label={`Search ${name}`} placeholder="Search records"
            value={search} onChange={event => change(0, { search: event.target.value, group })} />
        </label>
        {groups && groups.length > 1 && (
          <select aria-label={`Filter by ${groupLabel ?? 'type'}`} value={group}
            onChange={event => change(0, { search, group: event.target.value })}>
            <option value="">All {groupLabel ?? 'types'}</option>
            {groups.map(label => <option value={label} key={label}>{label}</option>)}
          </select>
        )}
        <span role="status" className="muted">
          {pages > 1 && `${start + 1}–${Math.min(start + pageSize, matches.length)} of `}
          {matches.length.toLocaleString()} {query || group ? 'matched' : 'total'}
        </span>
      </div>
      {review.selected && selected < 0 && (
        <p className="notice">Record <code>{review.selected}</code> is missing from this list.{' '}
          <button className="link" onClick={() => change(0, {})}>Show all records</button>
        </p>
      )}
      {!matches.length && (
        rows.length
          ? <p className="notice">No matching records. <button className="link" onClick={() => change(0, {})}>Clear filters</button></p>
          : <p className="notice">{empty ?? 'No records yet.'}</p>
      )}
      <ul className="plan-rows" aria-label={name}>
        {matches.slice(start, start + pageSize).map((row, index) => {
          const key = id(row)
          const open = key === review.selected
          const detailId = `${listId}-${index}`
          return (
            <li key={key}>
              <button className={`plan-record ghost${open ? ' selected' : ''}`}
                ref={open ? active : index === 0 ? first : undefined}
                aria-expanded={open} aria-controls={open ? detailId : undefined}
                onClick={() => { setPage(current); review.select(open ? undefined : key) }}>
                <ChevronDown aria-hidden />
                <span>
                  <strong className="syntax-string">{title(row)}</strong>
                  {summary && <span className="plan-brief">{summary(row)}</span>}
                </span>
                {category && <span className="plan-category">{category(row)}</span>}
              </button>
              {open && <div id={detailId} className="plan-detail">{details(row)}</div>}
            </li>
          )
        })}
      </ul>
      {pages > 1 && (
        <div className="plan-pagination">
          <button className="small" disabled={current === 0} onClick={() => paginate(current - 1)}>
            <ChevronLeft aria-hidden /> Previous
          </button>
          <span>Page {current + 1} of {pages}</span>
          <button className="small" disabled={current === pages - 1} onClick={() => paginate(current + 1)}>
            Next <ChevronRight aria-hidden />
          </button>
        </div>
      )}
    </div>
  )
}

export function Facts({ values }: { values: Record<string, ReactNode> }) {
  return (
    <dl className="plan-facts">
      {Object.entries(values).map(([label, value]) => (
        <div key={label}>
          <dt>{label}</dt>
          <dd>{value === '' || value == null ? 'Unknown' : value}</dd>
        </div>
      ))}
    </dl>
  )
}

export function list(values: readonly string[]) {
  return values.join(' · ') || 'None recorded'
}
