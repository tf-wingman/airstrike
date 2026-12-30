import { useEffect, useMemo, useState } from 'react'
import type { Definition, MatrixDraftPage, MatrixPage, SpecMatrix } from '../../generated'
import { Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { count } from '../resources/shared'
import { updateEntries } from './declarations'
import { columnNames, selectedCatalog, type Draft } from './MatrixEditorColumns'
import { Decision } from './MatrixEditorPreview'
import { pageRows } from './product'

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
      definition.matrices = updateEntries(base.matrices ?? [], original?.key, item)
      return {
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
