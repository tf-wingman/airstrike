import type {
  CellExpectation,
  CellIntent,
  Labels,
  MatrixCellEdit,
  MatrixPage,
  MatrixVariant,
  SpecMatrix,
} from '../../generated'

// These rows only exist for rendering. A save must use the pinned coordinates
// and never substitute the page for the stored matrix.
export type MatrixView = SpecMatrix & { page?: MatrixPage }

export function pageRows(page: MatrixPage): MatrixVariant[] {
  return page.rows.map(({ config, cells }) => {
    const decisions: Record<string, CellIntent> = {}
    for (const [column, cell] of Object.entries(cells)) {
      if (cell.intent && cell.intent !== 'undecided') decisions[column] = cell.intent
    }
    return { config, cells: decisions }
  })
}

export function pageView(saved: SpecMatrix, page: MatrixPage): MatrixView {
  return { ...saved, columns: page.columns, variants: pageRows(page), page }
}

export function sameConfig(a: Labels, b: Labels) {
  return (
    Object.keys(a).length === Object.keys(b).length &&
    Object.entries(a).every(([key, value]) => Object.hasOwn(b, key) && b[key] === value)
  )
}

export function localCell(matrix: SpecMatrix, config: Labels, column: string) {
  return matrix.product?.overrides?.find((row) => sameConfig(row.config, config))?.cells[column]
}

// Used only with complete, already selected coordinates, for chat and launch
// links. Domain membership and all edits are checked by the Rust reader.
export function selectedIntent(matrix: SpecMatrix, config: Labels, column: string) {
  const intent =
    localCell(matrix, config, column)?.intent ??
    matrix.product?.columns?.[column]?.intent ??
    matrix.product?.default
  return intent === 'undecided' ? undefined : intent
}

export function expectedAt(matrix: MatrixView, index: number, column: string) {
  return matrix.page?.rows[index]?.cells[column]?.expected
}

export function matchesExpectation(expected: CellExpectation, key: string) {
  return expected.behaviors?.length ? expected.behaviors.includes(key) : !key
}

export function matrixEdits(
  base: MatrixView,
  next: MatrixView,
  expectations: MatrixCellEdit[] = [],
): MatrixCellEdit[] {
  const edits = new Map<string, MatrixCellEdit>()
  const id = (config: Labels, column: string) =>
    JSON.stringify([column, ...base.dimensions.map((key) => config[key])])
  for (const edit of expectations) edits.set(id(edit.config, edit.column), edit)
  for (let i = 0; i < base.variants.length; i++) {
    const row = base.variants[i]
    const other = next.variants[i]
    if (row === other) continue
    if (!other || !sameConfig(row.config, other.config))
      throw new Error('The selected configuration changed. Reload the matrix.')
    for (const column of new Set([...Object.keys(row.cells), ...Object.keys(other.cells)])) {
      if (row.cells[column] === other.cells[column]) continue
      const key = id(row.config, column)
      edits.set(key, {
        ...edits.get(key),
        matrix: base.key,
        column,
        config: row.config,
        from: row.cells[column] ?? null,
        intent: other.cells[column] ?? 'undecided',
        reset_expected: edits.get(key)?.reset_expected ?? false,
      })
    }
  }
  return [...edits.values()]
}
