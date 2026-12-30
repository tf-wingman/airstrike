import type {
  CellExpectation,
  CellIntent,
  Definition,
  Filters,
  Labels,
  MatrixCellEdit,
  MatrixPage,
  MatrixVariant,
  SpecMatrix,
} from '../../generated'

// These rows only exist for rendering. A save must use the pinned coordinates
// and never substitute the page for the stored matrix.
export type MatrixView = SpecMatrix & { page?: MatrixPage }

export function matchesFilters(when: Filters, config: Labels) {
  return Object.entries(when).every(
    ([key, values]) => Object.hasOwn(config, key) && values.includes(config[key]),
  )
}

// Guard a concrete selection before offering a launch or chat command.
// This never generates coordinates. The server resolves the actual plan.
export function productLookup(definition: Definition, matrix: SpecMatrix) {
  if (!matrix.product) return
  const product = matrix.product
  const axes = matrix.dimensions.map((key) => ({
    key,
    values: new Set(
      Object.hasOwn(matrix.values, key)
        ? matrix.values[key]
        : definition.dimensions.find((d) => d.key === key)?.values,
    ),
  }))
  const id = (config: Labels) => JSON.stringify(axes.map(({ key }) => config[key]))
  const overrides = new Map(product.overrides?.map(({ config, cells }) => [id(config), cells]))
  const invalid = definition.exclusions.filter((rule) => rule.invalid)
  const defaults = new Set(
    matrix.columns.filter(
      (key) => (product.columns?.[key]?.intent ?? product.default) === 'required',
    ),
  )
  const columns = new Set(defaults)
  for (const cells of overrides.values()) {
    for (const [key, cell] of Object.entries(cells))
      if (cell.intent === 'required') columns.add(key)
  }
  function row(config: Labels) {
    if (
      Object.keys(config).length !== axes.length ||
      axes.some(({ key, values }) => !Object.hasOwn(config, key) || !values.has(config[key])) ||
      (matrix.profiles?.length && !matrix.profiles.some((p) => matchesFilters(p.when, config))) ||
      invalid.some((rule) => matchesFilters(rule.when, config))
    )
      return
    const cells = overrides.get(id(config))
    function intent(key: string) {
      const value = cells?.[key]?.intent ?? product.columns?.[key]?.intent ?? product.default
      return value === 'undecided' ? undefined : value
    }
    return {
      intent,
      expected: (key: string) => cells?.[key]?.expected ?? product.columns?.[key]?.expected,
      required: () =>
        !cells ? !!defaults.size : [...columns].some((c) => intent(c) === 'required'),
    }
  }
  return { row, columns, defaults, axes }
}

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
