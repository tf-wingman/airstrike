import { useEffect, useMemo, useRef, useState } from 'react'
import type { Definition, Labels, MatrixPage, MatrixPageRequest, SpecMatrix } from '../../generated'
import { Button, Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Pager } from './Grid'
import { resolveColumn } from './links'
import { pageView, sameConfig, type MatrixView } from './product'
import type { Selection } from './projection'

const height = 32
const width = 16

type Cursor = { offset: number; column: number; focus?: Labels; filters: Labels }
type Response = { key: string; page?: MatrixPage; error?: string }

export function useProductPage(
  matrix: SpecMatrix,
  definition: Definition,
  revision: number,
  selection?: Selection,
  pinned?: MatrixView,
  initial?: Labels,
) {
  const { api, target, navigate, route } = useWorkspace()
  const resetting = useRef<string | undefined>(undefined)
  const enabled = !!matrix.product
  function columnFor(selection?: Selection) {
    const column = selection && resolveColumn(definition, matrix, selection)
    const index = column ? matrix.columns.indexOf(column) : 0
    return Math.max(0, Math.floor(index / width))
  }
  const [cursor, move] = useState<Cursor>(() => ({
    offset: pinned?.page?.offset ?? 0,
    column: columnFor(selection),
    filters: {},
    focus: selection?.configuration ?? initial,
  }))
  const [response, setResponse] = useState<Response>()
  const [retry, setRetry] = useState(0)
  const columns = Math.min(cursor.column, Math.max(0, Math.ceil(matrix.columns.length / width) - 1))
  const query = JSON.stringify({
    revision,
    matrix: matrix.key,
    offset: cursor.offset,
    limit: height,
    focus: cursor.focus,
    columns: matrix.columns.slice(columns * width, (columns + 1) * width),
    when: Object.fromEntries(Object.entries(cursor.filters).map(([k, v]) => [k, [v]])),
  } satisfies MatrixPageRequest)
  const key = target.id + query
  const active = response?.key === key ? response : undefined
  const page = pinned?.page ?? active?.page
  const view = useMemo(() => page && pageView(matrix, page), [matrix, page])
  useEffect(() => {
    if (!enabled || pinned) return
    const controller = new AbortController()
    const signal = controller.signal
    async function load() {
      try {
        const page = await api.matrixPage(JSON.parse(query), signal)
        if (page.revision !== revision || page.matrix !== matrix.key)
          throw new Error('Matrix revision changed. Reload the page.')
        if (!signal.aborted) setResponse({ key, page })
      } catch (error) {
        if (!signal.aborted) setResponse({ key, error: errorMessage(error) })
      }
    }
    void load()
    return () => controller.abort()
  }, [enabled, api, key, query, matrix.key, revision, retry, pinned])

  // Resolve direct links and browser history by coordinate, never by an old
  // page number. Opening an inspector on the current page needs no round trip.
  useEffect(() => {
    const focus = selection?.configuration
    // Hash navigation completes after the local cursor change. Do not bring
    // back a missing coordinate while clearing its deep link.
    if (resetting.current && resetting.current === route.sub) return
    resetting.current = undefined
    if (!enabled || pinned || !focus) return
    const column = columnFor(selection)
    if (
      column === columns &&
      (page?.rows.some((r) => sameConfig(r.config, focus)) ||
        (cursor.focus && sameConfig(cursor.focus, focus)))
    )
      return
    move({ offset: 0, column, filters: {}, focus })
  }, [enabled, selection, pinned, page, columns, cursor.focus, route.sub])
  if (!enabled) return
  return {
    view,
    page,
    error: active?.error,
    loading: !page && !active?.error,
    filters: cursor.filters,
    disabled: !!pinned,
    setFilters: (filters: Labels) => move({ offset: 0, filters, column: columns }),
    reset: () => {
      if (selection?.configuration) {
        resetting.current = route.sub
        navigate('matrix', route.id, JSON.stringify({ matrix: matrix.key }))
      }
      setResponse(undefined)
      setRetry((n) => n + 1)
      move({ offset: 0, column: 0, filters: {} })
    },
    column: columns,
    columnCount: matrix.columns.length,
    go: (row: number, column = columns) =>
      move({ offset: row * height, column, filters: cursor.filters }),
  }
}

export type ProductNavigation = NonNullable<ReturnType<typeof useProductPage>>

export function ProductPages({ navigation }: { navigation: ProductNavigation }) {
  const { page, disabled, error, reset, go, column, columnCount } = navigation
  if (error)
    return (
      <Notice tone="danger">
        {error}{' '}
        <Button small onClick={reset}>
          Reset view
        </Button>
      </Notice>
    )
  if (!page)
    return (
      <span role="status" className="muted small-text">
        Loading configurations…
      </span>
    )
  if (page.total <= height && columnCount <= width && !Object.keys(navigation.filters).length)
    return null
  const row = Math.floor(page.offset / height)
  const pages = Math.ceil(page.total / height)
  return (
    <div className="spec-paging">
      <span>
        {page.matrix_totals && (
          <strong>{page.matrix_totals.required.toLocaleString()} required in matrix</strong>
        )}
        {disabled
          ? 'Save or discard before changing pages.'
          : 'Counts and bulk edits apply to this page.'}
      </span>
      {pages > 1 && (
        <form
          key={row}
          className="row"
          onSubmit={(event) => {
            event.preventDefault()
            const number = Number(new FormData(event.currentTarget).get('page'))
            if (!disabled && number >= 1 && number <= pages && Number.isInteger(number))
              go(number - 1)
          }}
        >
          <label>
            Page{' '}
            <input
              aria-label="Configuration page"
              disabled={disabled}
              name="page"
              type="number"
              min={1}
              max={pages}
              defaultValue={row + 1}
            />
          </label>
          <Button small type="submit" disabled={disabled}>
            Go
          </Button>
        </form>
      )}
      <Pager
        unit="configurations"
        size={height}
        total={page.total}
        page={row}
        onChange={go}
        disabled={disabled}
      />
      <Pager
        unit="columns"
        size={width}
        total={columnCount}
        page={column}
        onChange={(n) => go(row, n)}
        disabled={disabled}
      />
    </div>
  )
}
