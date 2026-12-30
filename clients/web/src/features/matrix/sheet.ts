import type { Behavior, CellIntent, Definition, Labels, SpecMatrix } from '../../generated'
import { displayReason } from '../../terms'
import { matchesFilters } from './case-link'
import { disabledCaseLookup } from './disabled'
import { expectedAt, matchesExpectation } from './product'
import { summarize, type Fact, type Selection } from './projection'

export function rowKey(axes: string[], config: Labels) {
  if (
    Object.keys(config).length !== axes.length ||
    !axes.every((key) => Object.hasOwn(config, key))
  )
    return
  return JSON.stringify(axes.map((key) => config[key]))
}

// Explicit behavior columns can expose an applicability gap. Grouped actions
// include only the behaviors the planner would request on this variant.
export function appliesToAction(rule: Behavior | undefined, config: Labels) {
  return !!rule && rule.expectation !== 'not_applicable' && matchesFilters(rule.when, config)
}

export function actionIncludes(
  matrix: SpecMatrix,
  index: number,
  column: string,
  behavior: string,
  rules: ReadonlyMap<string, Behavior>,
) {
  const expected = expectedAt(matrix, index, column)
  return expected
    ? matchesExpectation(expected, behavior)
    : !behavior || appliesToAction(rules.get(behavior), matrix.variants[index].config)
}

export function sheetColumns(definition: Definition, matrix: SpecMatrix) {
  const actions = new Map(definition.actions.map((item) => [item.key, item]))
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  return matrix.columns.map((column) => {
    const [kind, key] = column.split(':')
    const rule = kind === 'behavior' ? behaviors.get(key) : actions.get(key)
    const selection: Selection = { matrix: matrix.key, [kind]: key }
    return { column, name: rule?.name || key, selection }
  })
}

export type Light = 'pass' | 'partial' | 'fail' | 'not_run' | 'running'
export const lights: Record<Light, string> = {
  pass: 'Pass',
  partial: 'Attention',
  fail: 'Fail',
  not_run: 'Not run',
  running: 'Running',
}

// Index the frozen union once. A fact can be shared across matrices or
// visible through an action, but off cells in this sheet never inherit it.
export function sheetResults(
  definition: Definition,
  matrix: SpecMatrix,
  facts: Fact[],
  frozen: boolean,
) {
  const byRow = new Map(matrix.variants.map((row, i) => [rowKey(matrix.dimensions, row.config), i]))
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  const columns = new Set(matrix.columns)
  const hasDisabledCase = disabledCaseLookup(definition)
  const records = new Map<number, Map<string, Fact[]>>()
  for (const fact of facts) {
    const key = rowKey(matrix.dimensions, fact.config)
    if (key === undefined) continue
    const index = byRow.get(key)
    if (index === undefined) continue
    const add = (column: string) => {
      if (!columns.has(column) || matrix.variants[index].cells[column] !== 'required') return
      const row = records.get(index) ?? new Map<string, Fact[]>()
      const cell = row.get(column) ?? []
      cell.push(fact)
      row.set(column, cell)
      records.set(index, row)
    }
    if (fact.behavior) add('behavior:' + fact.behavior)
    const action = 'action:' + fact.action
    if (actionIncludes(matrix, index, action, fact.behavior, behaviors)) add(action)
  }
  const results = new Map<number, Map<string, SheetResult>>()
  for (const [index, row] of records) {
    const cells = new Map<string, SheetResult>()
    for (const [column, items] of row) {
      const visible = items.filter((item) => !hasDisabledCase(item))
      const disabled = items.length - visible.length
      const { state, active, selected, breakdown, counts } = summarize(visible, frozen)
      const light: Light | undefined =
        !frozen || !selected
          ? undefined
          : state === 'pass' || state === 'not_run' || state === 'fail' || state === 'running'
            ? state
            : 'partial'
      const reason = visible.length === 1 ? visible[0].result?.reason || visible[0].reason : ''
      const gap = counts.has('missing') || counts.has('unspecified') || counts.has('invalid')
      cells.set(column, {
        light,
        active,
        gap,
        disabled: disabled > 0 || undefined,
        detail: [breakdown, disabled && disabled + ' with disabled cases', displayReason(reason)]
          .filter(Boolean)
          .join(' · '),
      })
    }
    results.set(index, cells)
  }
  return results
}

export type SheetResult = {
  light?: Light
  active: boolean
  gap: boolean
  disabled?: boolean
  detail: string
}
export type Area = { rows: number[]; columns: string[] }

export function tally(matrix: SpecMatrix, { rows, columns }: Area) {
  let required = 0,
    skipped = 0,
    off = 0
  // An undecided cell occupies no storage. Count the recorded decisions
  // when a whole row or sheet is selected, even for a very wide grid.
  const all = columns === matrix.columns
  for (const i of rows) {
    const cells = matrix.variants[i].cells
    for (const col of all ? Object.keys(cells) : columns) {
      const value = cells[col]
      if (value === 'required') required++
      if (value === 'not_applicable') skipped++
      if (value === 'off') off++
    }
  }
  const total = rows.length * columns.length - skipped
  return {
    total,
    skipped,
    required,
    off,
    undecided: total - required - off,
    checked: total > 0 && required === total,
    mixed: required > 0 && required < total,
  }
}

// A bulk edit must preserve the explicit N/A decisions. Only the single
// cell inspector can reclassify those cells.
export function setIntent(
  matrix: SpecMatrix,
  area: Area,
  value?: CellIntent,
  individual = false,
): SpecMatrix {
  const selected = new Set(area.rows)
  // Reject an impossible edit before cloning potentially millions of
  // entries. This counts only the minimum encoded bytes of the proposed
  // cells. The server still validates the complete definition at save.
  if (value) {
    const perRow = area.columns.reduce(
      (bytes, column) => bytes + column.length + value.length + 5,
      0,
    )
    if (perRow * selected.size > 4 * 1024 * 1024) {
      throw new Error(
        'These decisions alone exceed the 4 MiB definition limit. Narrow the selection with filters.',
      )
    }
  }
  const one = individual && selected.size === 1 && area.columns.length === 1
  const variants = matrix.variants.map((row, i) => {
    if (!selected.has(i)) return row
    const cells = { ...row.cells }
    for (const column of area.columns) {
      if (!one && cells[column] === 'not_applicable') continue
      if (value === undefined) delete cells[column]
      else cells[column] = value
    }
    return { ...row, cells }
  })
  return { ...matrix, origin: 'manual', variants }
}

export function changes(base: SpecMatrix, next: SpecMatrix) {
  let changed = 0,
    added = 0,
    removed = 0
  for (let i = 0; i < base.variants.length; i++) {
    if (base.variants[i] === next.variants[i]) continue
    const prior = base.variants[i].cells
    const edited = next.variants[i].cells
    const columns = new Set([...Object.keys(prior), ...Object.keys(edited)])
    for (const column of columns) {
      const before = prior[column],
        after = edited[column]
      if (before === after) continue
      changed++
      if (before === 'required') removed++
      if (after === 'required') added++
    }
  }
  return { changed, added, removed }
}
