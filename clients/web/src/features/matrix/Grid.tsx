import { useMemo, useState, type KeyboardEvent } from 'react'
import { ChevronLeft, ChevronRight, Link2 } from 'lucide-react'
import type { Definition } from '../../generated'
import { displayReason } from '../../terms'
import { Button, Empty, IconButton, Search, Status } from '../../ui'
import { displayOutput } from '../execution/output'
import { count } from '../resources/shared'
import {
  configLabel,
  columnsFor,
  groupRows,
  markerLabels,
  stateOf,
  summarize,
  type Axis,
  type Fact,
  type GridView,
  type Marker,
  type Selection,
} from './projection'
import './grid.css'

export function Light({ state, label }: { state: Marker; label?: string }) {
  const text = label ?? markerLabels[state]
  return (
    <span className={`matrix-light matrix-light-${state}`}>
      {state === 'mapped' ? (
        <span className="status">
          <Link2 size={15} aria-hidden />
          {text}
        </span>
      ) : (
        <Status status={state === 'missing' ? 'warning' : state} label={text} />
      )}
    </span>
  )
}

function Legend({ frozen }: { frozen: boolean }) {
  return (
    <div className="matrix-legend" role="group" aria-label="Matrix status lights">
      {frozen ? (
        <>
          <Light state="pass" />
          <Light state="partial" label="Needs attention" />
          <Light state="fail" />
          <Light state="not_run" />
          <Light state="running" />
        </>
      ) : (
        <>
          <Light state="mapped" />
          <Light state="missing" />
          <Light state="unspecified" />
          <Light state="excluded" />
        </>
      )}
      <Light state="empty" label="Outside selection" />
    </div>
  )
}

export function Pager({
  page,
  total,
  size,
  unit,
  onChange,
  disabled,
}: {
  page: number
  total: number
  size: number
  unit: string
  onChange: (page: number) => void
  disabled?: boolean
}) {
  if (total <= size) return null
  return (
    <div className="row small-text">
      {(page * size + 1).toLocaleString()}–{Math.min((page + 1) * size, total).toLocaleString()} of{' '}
      {total.toLocaleString()} {unit}
      <IconButton
        small
        icon={ChevronLeft}
        label={`Previous ${unit}`}
        disabled={disabled || !page}
        onClick={() => onChange(page - 1)}
      />
      <IconButton
        small
        icon={ChevronRight}
        label={`Next ${unit}`}
        disabled={disabled || (page + 1) * size >= total}
        onClick={() => onChange(page + 1)}
      />
    </div>
  )
}

export function move(event: KeyboardEvent<HTMLButtonElement>) {
  const button = event.currentTarget
  const table = button.closest('table')
  const td = button.closest('td')
  const tr = button.closest('tr')
  if (!table || !td || !tr) return
  let row = tr.rowIndex
  let col = td.cellIndex
  let dx = 0,
    dy = 0
  switch (event.key) {
    case 'ArrowLeft':
      dx = -1
      break
    case 'ArrowRight':
      dx = 1
      break
    case 'ArrowUp':
      dy = -1
      break
    case 'ArrowDown':
      dy = 1
      break
    case 'Home':
      col = 0
      dx = 1
      break
    case 'End':
      col = tr.cells.length
      dx = -1
      break
    default:
      return
  }
  event.preventDefault()
  while (true) {
    row += dy
    col += dx
    const cell = table.rows[row]?.cells[col]
    if (!cell || row === 0 || col === 0) return
    const next = cell.querySelector('button')
    if (next) {
      next.focus()
      return
    }
  }
}

const rowSize = 32
const columnSize = 12

export function MatrixGrid({
  definition,
  facts,
  frozen,
  inspect,
  initial,
}: {
  definition: Definition
  facts: Fact[]
  frozen: boolean
  inspect: (selection: Selection) => void
  initial?: GridView
}) {
  const [axis, setAxis] = useState<Axis>(initial?.axis ?? 'action')
  const [dimension, setDimension] = useState(initial?.dimension ?? '')
  const [query, setQuery] = useState(initial?.query ?? '')
  const [state, setState] = useState(initial?.state ?? '')
  const [page, setPage] = useState(initial?.page ?? 0)
  const [columnPage, setColumnPage] = useState(initial?.columnPage ?? 0)
  const [focus, setFocus] = useState('')
  const [focused, setFocused] = useState(false)
  let description = ''
  const columns = useMemo(() => columnsFor(definition, axis), [definition, axis])
  const current = definition.dimensions.find((item) => item.key === dimension)
  const groupBy = current?.key ?? ''
  const grouped = useMemo(() => groupRows(facts, axis, groupBy), [facts, axis, groupBy])
  const states = useMemo(() => {
    const result = new Set(facts.map((fact) => stateOf(fact, frozen)))
    if (frozen && facts.some((fact) => fact.disposition === 'selected' && fact.result?.active))
      result.add('running')
    return result
  }, [facts, frozen])
  const normalized = query.trim().toLowerCase()
  const rows = useMemo(
    () =>
      grouped.filter((row) => {
        if (normalized && !configLabel(row.config).toLowerCase().includes(normalized)) return false
        if (!state) return true
        for (const group of row.columns.values()) {
          if (
            group.some(
              (fact) =>
                stateOf(fact, frozen) === state || (state === 'running' && fact.result?.active),
            )
          )
            return true
        }
        return false
      }),
    [grouped, normalized, state, frozen],
  )
  const rowIndex = Math.min(page, Math.max(0, Math.ceil(rows.length / rowSize) - 1))
  const columnIndex = Math.min(columnPage, Math.max(0, Math.ceil(columns.length / columnSize) - 1))
  const visibleRows = rows.slice(rowIndex * rowSize, (rowIndex + 1) * rowSize)
  const visibleColumns = columns.slice(columnIndex * columnSize, (columnIndex + 1) * columnSize)
  const keys = visibleRows.flatMap((row) =>
    visibleColumns.filter((col) => row.columns.has(col.key)).map((col) => row.key + col.key),
  )
  const tabStop = keys.includes(focus) ? focus : keys[0]
  const filtered = rows.length === grouped.length ? '' : rows.length.toLocaleString() + ' of '
  const totals =
    filtered + count(grouped.length, 'row') + ' · ' + count(facts.length, 'planning record')
  function open(selection: Selection) {
    const view = { axis, dimension: groupBy, query, state, page: rowIndex, columnPage: columnIndex }
    const changed = axis !== 'action' || groupBy || query || state || rowIndex || columnIndex
    inspect(changed ? { ...selection, view } : selection)
  }
  return (
    <section className="matrix-grid" aria-label="Operation matrix">
      <div className="toolbar matrix-controls">
        <Search
          value={query}
          onChange={(value) => {
            setQuery(value)
            setPage(0)
          }}
          placeholder="Filter configurations…"
        />
        <select
          aria-label="Group columns"
          value={axis}
          onChange={(e) => {
            setAxis(e.target.value as Axis)
            setColumnPage(0)
          }}
        >
          <option value="action">By operation</option>
          <option value="behavior">By expected behavior</option>
        </select>
        {definition.dimensions.length > 1 && (
          <select
            aria-label="Group rows"
            value={groupBy}
            onChange={(e) => {
              setDimension(e.target.value)
              setPage(0)
            }}
          >
            <option value="">All configurations</option>
            {definition.dimensions.map((item) => (
              <option key={item.key} value={item.key}>
                Group by {item.name}
              </option>
            ))}
          </select>
        )}
        <select
          aria-label="Show rows containing"
          value={state}
          onChange={(e) => {
            setState(e.target.value)
            setPage(0)
          }}
        >
          <option value="">All states</option>
          {Array.from(states, (value) => (
            <option key={value} value={value}>
              {markerLabels[value]}
            </option>
          ))}
          {state && !states.has(state as Marker) && (
            <option value={state}>{markerLabels[state as Marker]}</option>
          )}
        </select>
      </div>
      <Legend frozen={frozen} />
      {!rows.length ? (
        <Empty
          title="No matching configurations"
          action={
            <Button
              onClick={() => {
                setQuery('')
                setState('')
                setDimension('')
                setPage(0)
              }}
            >
              Clear filters
            </Button>
          }
        />
      ) : (
        <>
          <div className="matrix-scroll">
            <table aria-label={frozen ? 'Frozen results' : 'Working coverage'}>
              <thead>
                <tr>
                  <th scope="col">{current?.name ?? 'Configuration'}</th>
                  {visibleColumns.map((col) => (
                    <th scope="col" key={col.key}>
                      <button
                        type="button"
                        onClick={() => open(col.selection)}
                        title={`Inspect ${col.name} across all configurations`}
                      >
                        {col.group && <span className="muted small-text">{col.group}</span>}
                        {col.name}
                      </button>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {visibleRows.map((row) => (
                  <tr key={row.key}>
                    <th scope="row">
                      {Object.entries(row.config).length
                        ? Object.entries(row.config).map(([name, value]) => (
                            <div key={name} className="matrix-config">
                              <span className="muted">{name}</span>
                              <span>{value}</span>
                            </div>
                          ))
                        : 'Default'}
                    </th>
                    {visibleColumns.map((col) => {
                      const items = row.columns.get(col.key)
                      if (!items)
                        return (
                          <td key={col.key}>
                            <Light state="empty" />
                          </td>
                        )
                      const summary = summarize(items, frozen)
                      const key = row.key + col.key
                      const reason =
                        items.find((item) => stateOf(item, frozen) === summary.state) ??
                        items.find(
                          (item) =>
                            item.disposition === 'selected' && stateOf(item, frozen) !== 'pass',
                        ) ??
                        items[0]
                      const hint =
                        (frozen && reason.disposition === 'selected' && reason.result?.reason) ||
                        reason.reason
                      const label = [
                        col.group,
                        col.name,
                        configLabel(row.config),
                        markerLabels[summary.state],
                        summary.active && summary.state === 'fail' && 'Still running',
                        items.length > 1 && summary.breakdown,
                        displayOutput(displayReason(hint)),
                      ]
                        .filter(Boolean)
                        .join(' · ')
                      if (focused && key === focus) description = label
                      return (
                        <td key={col.key}>
                          <button
                            type="button"
                            onKeyDown={move}
                            title={label}
                            aria-label={label}
                            tabIndex={key === tabStop ? 0 : -1}
                            onFocus={() => {
                              setFocus(key)
                              setFocused(true)
                            }}
                            onBlur={() => setFocused(false)}
                            onClick={() => open({ ...col.selection, configuration: row.config })}
                          >
                            <span className="row">
                              <Light state={summary.state} />
                              {summary.active && summary.state === 'fail' && (
                                <Status status="running" compact />
                              )}
                            </span>
                            {items.length > 1 && (
                              <span className="matrix-counts">{summary.breakdown}</span>
                            )}
                          </button>
                        </td>
                      )
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="toolbar matrix-footer">
            <span className="muted small-text">{description || totals}</span>
            <Pager
              page={rowIndex}
              size={rowSize}
              total={rows.length}
              unit="rows"
              onChange={setPage}
            />
            <Pager
              page={columnIndex}
              size={columnSize}
              total={columns.length}
              unit="columns"
              onChange={setColumnPage}
            />
          </div>
        </>
      )}
    </section>
  )
}
