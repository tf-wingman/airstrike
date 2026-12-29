import type {
  Behavior,
  CellIntent,
  Definition,
  Dimension,
  Exclusion,
  MatrixVariant,
  SpecMatrix,
} from '../../generated'
import { appliesToAction } from './sheet'

type Configuration = MatrixVariant['config']
type Shape = Pick<SpecMatrix, 'columns' | 'dimensions' | 'values'>
type Catalog = Pick<Definition, 'dimensions' | 'exclusions'>
export type Fill = 'undecided' | 'required' | 'off'

export function dimensionsFor(shape: Shape, catalog: Catalog): Dimension[] {
  const shared = new Map(catalog.dimensions.map((item) => [item.key, item]))
  return shape.dimensions.map((key) => {
    const dimension = shared.get(key)
    if (!dimension) throw new Error(`Unknown dimension “${key}”.`)
    return Object.hasOwn(shape.values, key)
      ? { ...dimension, values: shape.values[key] }
      : dimension
  })
}

// Include dimension identities as well as values. Reordering a column is
// cosmetic, while two differently named axes can have the same values.
function identity(config: Configuration) {
  return JSON.stringify(
    Object.keys(config)
      .sort()
      .map((key) => [key, config[key]]),
  )
}

type Group = {
  rows: number
  cells: Map<string, { count: number; value: CellIntent }>
}

// Project onto the common axes. Splitting a row carries its decisions to
// each child. Merging retains a decision only if every source row agrees,
// including when a cell was deliberately left undecided.
function priorDecisions(base: SpecMatrix | undefined, shape: Shape, fill: Fill) {
  const common = shape.dimensions.filter((key) => base?.dimensions.includes(key))
  const project = (config: Configuration) => JSON.stringify(common.map((key) => config[key]))
  const groups = new Map<string, Group>()
  const columns = new Set(shape.columns)
  const existing = new Set(base?.columns)
  const added = shape.columns.filter((column) => !existing.has(column))
  let removedDecisions = 0
  for (const { config, cells } of base?.variants ?? []) {
    const key = project(config)
    const group: Group = groups.get(key) ?? { rows: 0, cells: new Map() }
    group.rows++
    for (const [column, value] of Object.entries(cells)) {
      if (!columns.has(column)) {
        removedDecisions++
        continue
      }
      const prior = group.cells.get(column)
      if (!prior) group.cells.set(column, { value, count: 1 })
      else if (prior.value === value) prior.count++
    }
    groups.set(key, group)
  }
  let conflicts = 0
  function decisions(config: Configuration) {
    const prior = groups.get(project(config))
    const cells: MatrixVariant['cells'] = {}
    if (fill !== 'undecided') {
      for (const column of prior ? added : shape.columns) cells[column] = fill
    }
    for (const [column, { count, value }] of prior?.cells ?? []) {
      if (count === prior?.rows) cells[column] = value
      else conflicts++
    }
    return cells
  }
  return { decisions, removedDecisions, conflicts: () => conflicts }
}

export type VariantPreview = {
  variants: MatrixVariant[]
  columns: string[]
  unresolved: Map<string, number>
  added: number
  removed: number
  removedDecisions: number
  conflicts: number
  skipped: Map<Exclusion, bigint>
}

// Expand only after merging rows and filling new cells. Each child inherits
// the action's decision only where the planner would resolve that behavior.
// A tick with no match is a planning gap that a set of N/A cells cannot express.
function expandDecisions(
  row: MatrixVariant,
  groups: ReadonlyMap<string, Behavior[]>,
  unresolved: Map<string, number>,
) {
  if (!groups.size) return
  for (const [column, intent] of Object.entries(row.cells)) {
    const behaviors = groups.get(column)
    if (!behaviors) continue
    delete row.cells[column]
    let matched = false
    for (const behavior of behaviors) {
      const applicable = appliesToAction(behavior, row.config)
      matched ||= applicable
      row.cells['behavior:' + behavior.key] = applicable ? intent : 'not_applicable'
    }
    if (!matched && intent !== 'not_applicable')
      unresolved.set(column, (unresolved.get(column) ?? 0) + 1)
  }
}

// null selects the Cartesian product. An explicit list (even an empty one)
// represents the operator's sparse selection. The editor never widens it
// on reopen, rename or reorder. New axes expand only the selected rows.
export function generateVariants(
  shape: Shape,
  catalog: Catalog,
  base: SpecMatrix | undefined,
  selection: Configuration[] | null,
  fill: Fill,
  expanded: ReadonlyMap<string, Behavior[]> = new Map(),
): VariantPreview {
  const axes = dimensionsFor(shape, catalog)
  const prior = priorDecisions(base, shape, fill)
  const columns = shape.columns.flatMap((column) => {
    const group = expanded.get(column)
    if (!group) return [column]
    if (!group.length) throw new Error('An action needs at least one behavior to expand.')
    return group.map((rule) => 'behavior:' + rule.key)
  })
  if (columns.length > 16_384) throw new Error('A matrix can have at most 16,384 columns.')
  const unresolved = new Map<string, number>()
  const variants: MatrixVariant[] = []
  const old = new Set(base?.variants.map(({ config }) => identity(config)))
  const seen = new Set<string>()
  const skipped = new Map<Exclusion, bigint>()
  let added = 0
  let bytes = 0
  const encoder = new TextEncoder()

  // Reject invalid combinations at the first fully determined prefix.
  // Ordinary run exclusions stay visible as part of the declared scope.
  type Constraint = { rule: Exclusion; test: [string, Set<string>][] }
  const choices = axes.map((axis) => new Set(axis.values))
  const constraints = Array.from({ length: axes.length + 1 }, () => [] as Constraint[])
  for (const rule of catalog.exclusions) {
    if (!rule.invalid) continue
    const test: Constraint['test'] = []
    let depth = 0
    for (const [key, values] of Object.entries(rule.when)) {
      const pos = shape.dimensions.indexOf(key)
      if (pos < 0 || !values.some((value) => choices[pos].has(value))) {
        depth = -1
        break
      }
      const allowed = new Set(values)
      if (axes[pos].values.every((value) => allowed.has(value))) continue
      depth = Math.max(depth, pos + 1)
      test.push([key, allowed])
    }
    if (depth >= 0) constraints[depth].push({ rule, test })
  }
  const seeds = new Set<string>()
  let work = 0
  for (const seed of selection ?? [{}]) {
    const signature = JSON.stringify(
      axes.map(({ key }) => (Object.hasOwn(seed, key) ? seed[key] : null)),
    )
    if (seeds.has(signature)) continue
    seeds.add(signature)
    const domain = axes.map(({ key, values }, i) =>
      !Object.hasOwn(seed, key) ? values : choices[i].has(seed[key]) ? [seed[key]] : [],
    )
    if (domain.some((values) => !values.length)) continue
    const config: Configuration = {}
    function visit(index: number) {
      // Even a grid with no output rows can have a very large product if
      // the final axis rules out every combination. Bound preview work too.
      work += 1 + constraints[index].length
      if (work > 2_000_000)
        throw new Error(
          'Too many combinations to preview. Narrow the values or add individual rows.',
        )
      for (const { rule, test } of constraints[index]) {
        if (test.every(([key, values]) => values.has(config[key]))) {
          const count = domain.slice(index).reduce((n, values) => n * BigInt(values.length), 1n)
          skipped.set(rule, (skipped.get(rule) ?? 0n) + count)
          return
        }
      }
      if (index < axes.length) {
        for (const value of domain[index]) {
          config[axes[index].key] = value
          visit(index + 1)
        }
        return
      }
      const key = identity(config)
      if (seen.has(key)) return
      seen.add(key)
      if (!old.delete(key)) added++
      const row = { config: { ...config }, cells: prior.decisions(config) }
      expandDecisions(row, expanded, unresolved)
      bytes += encoder.encode(JSON.stringify(row)).length
      if (variants.length >= 16_384 || bytes > 4 * 1024 * 1024)
        throw new Error(
          'This selection exceeds 16,384 variants or 4 MiB. Choose fewer values or add individual rows.',
        )
      variants.push(row)
    }
    visit(0)
  }
  return {
    variants,
    columns,
    unresolved,
    added,
    removed: old.size,
    removedDecisions: prior.removedDecisions,
    conflicts: prior.conflicts(),
    skipped,
  }
}
