import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { MousePointerClick, Play, SlidersHorizontal, X } from 'lucide-react'
import type { Definition, Labels, MatrixCellEdit, SpecMatrix } from '../../generated'
import { sameConfig } from './product'
import { useChatDock } from '../../shell/chatDock'
import { Button, Empty, IconButton, Notice, Search, Status } from '../../ui'
import { count } from '../resources/shared'
import { matrixSelection, type MatrixSource } from './chatSelection'
import { Pager } from './Grid'
import { ProductPages, type ProductNavigation } from './ProductPages'
import { type Fact, type Selection, configLabel } from './projection'
import { Box, BulkTick, SpecCell, type SetArea } from './SpecCell'
import { lights, rowKey, sheetColumns, sheetResults, tally, type Light } from './sheet'
import './spec-grid.css'

const pageSize = 32
const columnSize = 16

// Keep repeated first-axis values distinguishable in the pinned mobile
// column, even when their siblings are currently filtered out or off-page.
function qualifiers({ dimensions, variants }: SpecMatrix) {
  const groups = new Map<string, { first: Labels; varying: Set<string> }>()
  const [axis, ...rest] = dimensions
  if (!rest.length) return groups
  for (const { config } of variants) {
    const key = config[axis]
    const group = groups.get(key)
    if (!group) groups.set(key, { first: config, varying: new Set() })
    else for (const name of rest) if (config[name] !== group.first[name]) group.varying.add(name)
  }
  return groups
}

export function SpecGrid({
  navigation,
  expectations,
  launchRow,
  showSpecification,
  definition,
  matrix,
  base,
  facts,
  source,
  focusRun = false,
  disabled,
  inspect,
  change,
}: {
  navigation?: ProductNavigation
  expectations?: MatrixCellEdit[]
  launchRow?: (variant: Labels) => void
  showSpecification?: () => void
  definition: Definition
  matrix: SpecMatrix
  base: SpecMatrix
  facts: Fact[]
  source: MatrixSource
  focusRun?: boolean
  disabled: boolean
  inspect: (s: Selection) => void
  change: SetArea
}) {
  const frozen = !!source.run_id
  const { picking, pick, selected, startPicking, cancelPicking } = useChatDock()
  const pinned =
    selected?.page === 'matrix' &&
    selected.target_id === source.target_id &&
    selected.revision === source.revision &&
    selected.run_id === source.run_id &&
    selected.key === matrix.key
      ? selected
      : undefined
  const pinnedKey = pinned && rowKey(matrix.dimensions, pinned.config)
  const scroller = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    // A column at the right edge can move outside the grid when chat opens.
    if (pinned?.kind === 'cell') {
      scroller.current
        ?.querySelector('td[data-chat-selected]')
        ?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
    }
  }, [pinned])
  useEffect(() => {
    if (!pinned) return
    // Opening chat reflows the grid or covers it with a dialog. A double-click
    // can otherwise land on a different control, even a whole-column tick.
    function finishPick(event: MouseEvent) {
      if (event.detail <= 1) return window.removeEventListener('click', finishPick, true)
      event.preventDefault()
      event.stopPropagation()
    }
    window.addEventListener('click', finishPick, true)
    return () => window.removeEventListener('click', finishPick, true)
  }, [pinned])
  const attach = (index: number, column?: string) =>
    pick(matrixSelection(source, base, index, column))
  const [query, setQuery] = useState('')
  const [localFilters, setLocalFilters] = useState<Labels>({})
  const filters = navigation?.filters ?? localFilters
  const setFilters = navigation?.setFilters ?? setLocalFilters
  const [runOnly, setRunOnly] = useState(focusRun)
  const [expanded, setExpanded] = useState(false)
  const [allDimensions, setAllDimensions] = useState(false)
  const [light, setLight] = useState<Light>()
  const [page, setPage] = useState(0)
  const [horizontal, setHorizontal] = useState(0)
  const columns = useMemo(() => sheetColumns(definition, matrix), [definition, matrix])
  const results = useMemo(
    () => sheetResults(definition, matrix, facts, frozen),
    [definition, matrix, facts, frozen],
  )
  const runRows = useMemo(() => {
    const selected = new Set<number>()
    if (frozen) {
      for (const [index, cells] of results) {
        for (const cell of cells.values()) {
          if (cell.light) {
            selected.add(index)
            break
          }
        }
      }
    }
    return selected
  }, [results, frozen])
  const partial = runRows.size > 0 && runRows.size < matrix.variants.length
  const hosts = useMemo(
    () => new Map(definition.hosts.map((h) => [h.key, h.name || h.key])),
    [definition.hosts],
  )
  const dims = matrix.dimensions
  const varying = useMemo(() => qualifiers(matrix), [matrix])
  const axes = useMemo(
    () =>
      dims.map((key) => ({
        key,
        label: definition.dimensions.find((item) => item.key === key)?.name || key,
        values: matrix.product
          ? Object.hasOwn(matrix.values, key)
            ? matrix.values[key]
            : (definition.dimensions.find((d) => d.key === key)?.values ?? [])
          : [...new Set(matrix.variants.map((v) => v.config[key]))],
      })),
    [definition, matrix, dims],
  )
  const primary = axes.length ? axes : [{ key: '', label: 'Configuration', values: [] }]
  const display = (key: string, value: string) =>
    !key ? 'Base' : key === 'host' ? (hosts.get(value) ?? value) : value
  const matches = useMemo(() => {
    const tokens = query.trim().toLowerCase().split(/\s+/).filter(Boolean)
    const selected = Object.entries(filters)
    return matrix.variants.flatMap(({ config }, i) => {
      if (partial && runOnly && !runRows.has(i)) return []
      if (!selected.every(([key, value]) => config[key] === value)) return []
      if (tokens.length) {
        const text = [...dims.map((key) => config[key]), hosts.get(config.host)]
          .join(' ')
          .toLowerCase()
        if (!tokens.every((token) => text.includes(token))) return []
      }
      return [i]
    })
  }, [matrix, dims, filters, query, hosts, partial, runOnly, runRows])
  const stats = useMemo(() => {
    const totals = { pass: 0, fail: 0, partial: 0, not_run: 0, running: 0, gap: 0, disabled: 0 }
    for (const i of matches) {
      for (const cell of results.get(i)?.values() ?? []) {
        if (cell.light) totals[cell.light]++
        if (cell.gap) totals.gap++
        if (cell.disabled) totals.disabled++
      }
    }
    return totals
  }, [results, matches])
  const rows = light
    ? matches.filter((i) =>
        [...(results.get(i)?.values() ?? [])].some((cell) => cell.light === light),
      )
    : matches
  const rowPage = Math.min(page, Math.max(Math.ceil(rows.length / pageSize) - 1, 0))
  const colPage = Math.min(horizontal, Math.max(Math.ceil(columns.length / columnSize) - 1, 0))
  const visible = rows.slice(rowPage * pageSize, (rowPage + 1) * pageSize)
  const shown = columns.slice(colPage * columnSize, (colPage + 1) * columnSize)
  const filtered = { rows, columns: matrix.columns }
  const bounds = tally(matrix, filtered)
  const filterCount = Object.keys(filters).length
  const editable = !frozen && !disabled
  const paged = rows.length > pageSize || columns.length > columnSize
  const partialPage =
    !!navigation?.page &&
    (navigation.page.total > matrix.variants.length ||
      navigation.columnCount > matrix.columns.length)
  const reset = () => {
    setFilters({})
    setQuery('')
    setLight(undefined)
    setRunOnly(false)
    setPage(0)
  }
  return (
    <section
      className="spec-grid"
      data-compact={!allDimensions || undefined}
      data-picking={picking || undefined}
      aria-label={matrix.name + ' grid'}
    >
      {frozen && !runRows.size && !navigation?.loading && !navigation?.error && (
        <Notice>
          This run selected no requirements from {partialPage ? 'this page' : 'this matrix'}.{' '}
          {showSpecification && (
            <Button small onClick={showSpecification}>
              View specification
            </Button>
          )}
        </Notice>
      )}
      <div className="spec-grid-bar">
        <div className="toolbar">
          <Search
            label="Filter configurations"
            placeholder={partialPage ? 'Search this page…' : 'Filter configurations…'}
            value={query}
            onChange={(text) => {
              setQuery(text)
              setPage(0)
            }}
          />
          {!!axes.length && (
            <Button
              aria-pressed={expanded}
              aria-expanded={expanded}
              icon={SlidersHorizontal}
              onClick={() => setExpanded(!expanded)}
            >
              Filters{filterCount ? ' (' + filterCount + ')' : ''}
            </Button>
          )}
          <Button
            variant="quiet"
            icon={picking ? X : MousePointerClick}
            aria-pressed={picking}
            title={
              picking
                ? 'Cancel selection (Escape)'
                : 'Select a cell or row for chat (Alt+click or Alt+Enter)'
            }
            onClick={picking ? cancelPicking : startPicking}
          >
            {picking ? 'Cancel selection' : 'Select for chat'}
          </Button>
          {partial && (
            <Button
              aria-pressed={runOnly}
              title={count(runRows.size, 'configuration') + ' selected by this run'}
              onClick={() => {
                setRunOnly(!runOnly)
                setPage(0)
              }}
            >
              This run only
            </Button>
          )}
          {(filterCount > 0 || light) && (
            <Button variant="quiet" small onClick={reset} disabled={navigation?.disabled}>
              Clear
            </Button>
          )}
        </div>
        {frozen ? (
          <div className="spec-key" role="group" aria-label="Execution lights">
            {(Object.keys(lights) as Light[]).map((key) => (
              <button
                type="button"
                key={key}
                aria-label={lights[key] + ' ' + stats[key].toLocaleString()}
                aria-pressed={light === key}
                disabled={!stats[key] && light !== key}
                title={'Filter rows with ' + lights[key].toLowerCase() + ' cells'}
                onClick={() => {
                  setLight(light === key ? undefined : key)
                  setPage(0)
                }}
              >
                <Status status={key} label={lights[key]} />
                <strong>{stats[key].toLocaleString()}</strong>
              </button>
            ))}
          </div>
        ) : (
          <div className="spec-key" role="group" aria-label="Coverage decisions">
            <span>
              <Box value="required" />
              Required <strong>{bounds.required.toLocaleString()}</strong>
            </span>
            <span>
              <Box value="off" />
              Off <strong>{bounds.off.toLocaleString()}</strong>
            </span>
            <span>
              <Box />
              Undecided <strong>{bounds.undecided.toLocaleString()}</strong>
            </span>
            <span>
              <Box value="not_applicable" />
              N/A <strong>{bounds.skipped.toLocaleString()}</strong>
            </span>
            {stats.disabled > 0 && (
              <span title="Requirements with disabled test cases">
                Disabled <strong>{stats.disabled.toLocaleString()}</strong>
              </span>
            )}
            {stats.gap > 0 && (
              <span className="spec-missing" title="Missing cases or expectations">
                {count(stats.gap, 'gap')}
              </span>
            )}
          </div>
        )}
      </div>
      {picking && (
        <div className="spec-pick-hint" role="status">
          Select a cell or row for chat. Ticks stay unchanged. Press Escape to cancel.
        </div>
      )}
      {expanded && (
        <div className="spec-filter">
          {axes.map(({ key, label, values }) => (
            <label key={key}>
              {label}
              <select
                disabled={navigation?.disabled}
                value={Object.hasOwn(filters, key) ? filters[key] : ''}
                onChange={(e) => {
                  const next = { ...filters, [key]: e.target.value }
                  if (!e.target.value) delete next[key]
                  setFilters(next)
                  setPage(0)
                }}
              >
                <option value="">All</option>
                {values.map((v) => (
                  <option key={v} value={v}>
                    {display(key, v)}
                  </option>
                ))}
              </select>
            </label>
          ))}
        </div>
      )}
      {navigation && <ProductPages navigation={navigation} />}
      {navigation?.loading || navigation?.error ? null : rows.length === 0 || !columns.length ? (
        <Empty
          title={
            (matrix.variants.length || filterCount) && columns.length
              ? 'No matching configurations'
              : 'No cells yet'
          }
          description={
            (matrix.variants.length || filterCount) && columns.length
              ? 'Adjust or clear the filters.'
              : 'Edit the matrix to add columns and generate configurations.'
          }
          action={
            !!(query || light || filterCount) && (
              <Button onClick={reset} disabled={navigation?.disabled}>
                Clear filters
              </Button>
            )
          }
        />
      ) : (
        <>
          {paged && (
            <div className="spec-paging">
              {editable && (
                <span>
                  <BulkTick
                    matrix={matrix}
                    label="All matching rows across pages"
                    area={filtered}
                    change={change}
                    disabled={disabled || picking}
                  />
                  All {count(rows.length, 'matching row')} · {bounds.skipped} skipped
                  {rows.length > pageSize && <span>Column ticks apply to all matching rows.</span>}
                </span>
              )}
              <Pager
                page={rowPage}
                total={rows.length}
                size={pageSize}
                unit="configurations"
                onChange={setPage}
              />
              <Pager
                page={colPage}
                total={columns.length}
                size={columnSize}
                unit="columns"
                onChange={setHorizontal}
              />
            </div>
          )}
          <div className="spec-scroll" ref={scroller}>
            <table aria-label={matrix.name + (frozen ? ' execution' : ' specification')}>
              <thead>
                <tr>
                  {primary.map(({ key, label }, i) => (
                    <th scope="col" key={key} className="spec-axis">
                      <div>
                        {editable && i === 0 && (
                          <BulkTick
                            matrix={matrix}
                            label={paged || partialPage ? 'This page only' : 'All matching rows'}
                            area={{ rows: visible, columns: shown.map((c) => c.column) }}
                            change={change}
                            disabled={disabled || picking}
                          />
                        )}
                        <span>
                          {label}
                          {editable && (paged || partialPage) && i === 0 && (
                            <small className="spec-page-only">This page</small>
                          )}
                        </span>
                      </div>
                      {dims.length > 1 && i === 0 && (
                        <button
                          type="button"
                          className="spec-expand"
                          aria-expanded={allDimensions}
                          onClick={() => setAllDimensions(!allDimensions)}
                        >
                          {allDimensions ? 'Collapse' : dims.length + ' parameters'}
                        </button>
                      )}
                    </th>
                  ))}
                  {shown.map(({ column, name, selection }) => (
                    <th scope="col" className="spec-heading" key={column}>
                      <div>
                        <button
                          type="button"
                          title={'Inspect ' + name}
                          disabled={picking}
                          onClick={() => inspect(selection)}
                        >
                          {name}
                        </button>
                        {editable && (
                          <BulkTick
                            matrix={matrix}
                            label={
                              name +
                              ' for all ' +
                              count(rows.length, 'matching row') +
                              (partialPage ? ' on this page' : '')
                            }
                            area={{ rows, columns: [column] }}
                            change={change}
                            disabled={disabled || picking}
                          />
                        )}
                      </div>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {visible.map((index, j) => {
                  const { config, cells } = matrix.variants[index]
                  const description = configLabel(config)
                  const pin =
                    pinnedKey !== undefined && rowKey(dims, config) === pinnedKey
                      ? pinned
                      : undefined
                  return (
                    <tr key={index} data-chat-selected={pin?.kind === 'row' || undefined}>
                      {primary.map(({ key }, i) => {
                        const As = i === 0 ? 'th' : 'td'
                        return (
                          <As
                            key={key}
                            scope={i === 0 ? 'row' : undefined}
                            className="spec-axis"
                            title={picking ? 'Select row for chat · ' + description : config[key]}
                            onClickCapture={(event) => {
                              if (!picking && !event.altKey) return
                              event.preventDefault()
                              event.stopPropagation()
                              attach(index)
                            }}
                            onKeyDownCapture={(event) => {
                              if (event.altKey && event.key === 'Enter') {
                                event.preventDefault()
                                attach(index)
                              }
                            }}
                          >
                            <div>
                              {picking && i === 0 && (
                                <IconButton
                                  small
                                  icon={MousePointerClick}
                                  label={'Select row for chat · ' + description}
                                />
                              )}
                              {editable && !picking && i === 0 && (
                                <BulkTick
                                  matrix={matrix}
                                  label={
                                    (partialPage ? 'Visible columns for ' : 'All columns for ') +
                                    description
                                  }
                                  area={{ rows: [index], columns: matrix.columns }}
                                  change={change}
                                  disabled={disabled}
                                />
                              )}
                              <span>
                                {display(key, config[key])}
                                {i === 0 && (
                                  <small className="spec-qualifiers">
                                    {dims
                                      .filter((d) => varying.get(config[key])?.varying.has(d))
                                      .map((d) => display(d, config[d]))
                                      .join(' · ')}
                                  </small>
                                )}
                              </span>
                              {i === 0 &&
                                editable &&
                                !picking &&
                                launchRow &&
                                Object.values(cells).includes('required') && (
                                  <IconButton
                                    className="spec-launch-row"
                                    small
                                    icon={Play}
                                    label={'Run configuration · ' + description}
                                    title="Preview this row’s ticked requirements"
                                    onClick={() => launchRow(config)}
                                  />
                                )}
                            </div>
                          </As>
                        )
                      })}
                      {shown.map(({ name, column, selection }, k) => (
                        <SpecCell
                          key={column}
                          label={name + ' · ' + description}
                          result={results.get(index)?.get(column)}
                          intent={cells[column]}
                          changed={
                            base.variants[index].cells[column] !== cells[column] ||
                            !!expectations?.some(
                              (e) => e.column === column && sameConfig(e.config, config),
                            )
                          }
                          frozen={frozen}
                          disabled={disabled}
                          picking={picking}
                          selected={pin?.kind === 'cell' && pin.column === column}
                          pick={() => attach(index, column)}
                          focusable={j === 0 && k === 0}
                          change={(value) => change({ rows: [index], columns: [column] }, value)}
                          inspect={() => inspect({ ...selection, configuration: config })}
                        />
                      ))}
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
          <div className="spec-foot">
            <span>
              {rows.length !== matrix.variants.length ? rows.length + ' of ' : ''}
              {count(matrix.variants.length, 'configuration')} ·{' '}
              {count(matrix.columns.length, 'column')}
            </span>
            <span>
              {picking
                ? 'Arrow keys move between cells. Enter or Space selects.'
                : frozen
                  ? 'Select a light for assertions and logs. A dash has no verdict.'
                  : editable
                    ? 'Space toggles a cell. Enter opens the details. Bulk changes skip N/A.'
                    : 'Select a cell to inspect its rules and cases.'}
            </span>
          </div>
        </>
      )}
    </section>
  )
}
