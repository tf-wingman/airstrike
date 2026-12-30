import { useEffect, useMemo, useState } from 'react'
import type { Definition, MatrixDraftPage, MatrixPage, SpecMatrix } from '../../generated'
import { Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { count } from '../resources/shared'
import { updateEntries } from './declarations'
import { columnNames, selectedCatalog, type Draft } from './MatrixEditorColumns'
import { Decision } from './MatrixEditorPreview'
import { pageRows, productLookup } from './product'

// A changed layout can remove coordinates. Trim only the proposal, keep the
// original draft intact, and require confirmation of this exact server preview.
function retained(definition: Definition, item: SpecMatrix) {
  const product = item.product!
  const domain = productLookup(definition, item)!
  const known = new Set(item.columns)
  let removed = 0
  function keep(cells: NonNullable<typeof product.columns>, supported: boolean) {
    const entries = Object.entries(cells)
    const kept = entries.filter(([key]) => supported && known.has(key))
    removed += entries.length - kept.length
    return Object.fromEntries(kept)
  }
  const columns = keep(product.columns ?? {}, true)
  const overrides = product.overrides?.flatMap(({ config, cells }) => {
    const trimmed = keep(cells, !!domain.row(config))
    return Object.keys(trimmed).length ? [{ config, cells: trimmed }] : []
  })
  if (!removed) return { matrix: item, removed }
  return { matrix: { ...item, product: { ...product, columns, overrides } }, removed }
}

type Result = { request: MatrixDraftPage; page?: MatrixPage; error?: string }

// Preview exactly the compact definition that the user can save, including
// inline declarations. An old response can never unlock an unreviewed edit.
export function useProductPreview(
  base: Definition,
  revision: number,
  original: SpecMatrix | undefined,
  draft: Draft,
  item?: SpecMatrix,
) {
  const { api } = useWorkspace()
  const [response, setResponse] = useState<Result>()
  const proposal = useMemo(() => {
    if (!item) return {}
    if (!item.columns.length)
      return { hint: 'Add an operation or expected behavior to preview the matrix.' }
    if (!item.key || !item.name) return { hint: 'Name the matrix to preview its configurations.' }
    try {
      const definition = selectedCatalog(base, { ...draft, matrix: item })
      const { matrix, removed } = retained(definition, item)
      definition.matrices = updateEntries(base.matrices ?? [], original?.key, matrix)
      return {
        removed,
        request: {
          definition,
          query: {
            matrix: item.key,
            revision,
            offset: 0,
            limit: 5,
            columns: item.columns.slice(0, 20),
            when: {},
          },
        },
      }
    } catch (error) {
      return { error: errorMessage(error) }
    }
  }, [base, revision, original, draft, item])
  const request = proposal.request
  useEffect(() => {
    if (!request) return
    const controller = new AbortController()
    const signal = controller.signal
    const timer = window.setTimeout(async () => {
      try {
        const page = await api.previewMatrix(request, signal)
        if (page.revision !== revision || page.matrix !== request.query.matrix)
          throw new Error('The preview belongs to another matrix revision.')
        if (!signal.aborted) setResponse({ request, page })
      } catch (error) {
        if (!signal.aborted) setResponse({ request, error: errorMessage(error) })
      }
    }, 100)
    return () => {
      window.clearTimeout(timer)
      controller.abort()
    }
  }, [request, api, revision])
  const current = response?.request === request ? response : undefined
  return {
    page: current?.page,
    definition: current?.page ? request?.definition : undefined,
    hint: proposal.hint,
    removed: proposal.removed ?? 0,
    error: proposal.error ?? current?.error,
  }
}

export function ProductPreview({
  draft,
  result,
}: {
  draft: Draft
  result: ReturnType<typeof useProductPreview>
}) {
  const { page, error, hint } = result
  if (error) return <Notice tone="danger">{error}</Notice>
  if (!page)
    return (
      <span role="status" className="muted small-text">
        {hint || 'Checking combinations…'}
      </span>
    )
  if (!page.total)
    return (
      <Notice tone="warning">
        No supported combinations match these values. Try a different selection.
      </Notice>
    )
  const { matrix, catalog } = draft
  const names = columnNames(catalog)
  const rows = pageRows(page)
  const partial = page.total > rows.length || matrix.columns.length > page.columns.length
  return (
    <>
      {result.removed > 0 && (
        <Notice tone="warning">
          This layout removes {count(result.removed, 'column or cell override')}, including any
          associated expectations. Restore the selection to keep them.
        </Notice>
      )}
      <div className="toolbar matrix-preview-counts">
        <strong aria-live="polite">
          {count(page.total, 'configuration')} × {count(matrix.columns.length, 'column')}
        </strong>
        {partial && (
          <span className="muted small-text">
            Showing the first {rows.length} × {page.columns.length}
          </span>
        )}
      </div>
      <div className="table-wrap matrix-preview-table">
        <table aria-label="Configuration preview">
          <thead>
            <tr>
              {matrix.dimensions.length ? (
                matrix.dimensions.map((k) => (
                  <th scope="col" key={k}>
                    {catalog.dimensions.find((d) => d.key === k)?.name || k}
                  </th>
                ))
              ) : (
                <th scope="col">Configuration</th>
              )}
              {page.columns.map((k) => (
                <th className="matrix-preview-decision" scope="col" key={k}>
                  {names.get(k) || k}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(({ config, cells }, i) => (
              <tr key={i}>
                {matrix.dimensions.length ? (
                  matrix.dimensions.map((k) => <td key={k}>{config[k]}</td>)
                ) : (
                  <td>Base</td>
                )}
                {page.columns.map((k) => (
                  <td className="matrix-preview-decision" key={k}>
                    <Decision intent={cells[k]} />
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  )
}
