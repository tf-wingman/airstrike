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
type Shape = Pick<SpecMatrix, 'columns' | 'dimensions' | 'values' | 'profiles'>
type Catalog = Pick<Definition, 'dimensions' | 'exclusions'>
export type Fill = 'undecided' | 'required' | 'off'

export function dimensionsFor(shape: Shape, catalog: Catalog): Dimension[] {
  const shared = new Map(catalog.dimensions.map((item) => [item.key, item]))
  return shape.dimensions.map((key) => {
    const dimension = shared.get(key)
    if (!dimension) throw new Error(`Unknown parameter “${key}”.`)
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
  unsupported: bigint
}

// One bit per supported profile. Intersecting the masks along a prefix keeps
// the profiles that can still match. A row matching several is visited once.
function profileIndex(shape: Shape, axes: Dimension[], catalog: Catalog) {
  if (!shape.profiles?.length) return
  if (shape.profiles.length > 1024) throw new Error('A matrix can have at most 1,024 profiles.')
  const shared = new Map(catalog.dimensions.map((axis) => [axis.key, new Set(axis.values)]))
  const all = (1n << BigInt(shape.profiles.length)) - 1n
  const wildcard = axes.map(() => all)
  const masks = axes.map(() => new Map<string, bigint>())
  const order = axes.map(({ values }) => new Map(values.map((value, i) => [value, i])))
  const options = axes.map(() => new Map<bigint, string[]>())
  for (const [i, profile] of shape.profiles.entries()) {
    const bit = 1n << BigInt(i)
    const label = profile.name || String(i + 1)
    const filters = Object.entries(profile.when)
    if (!filters.length) throw new Error(`Profile “${label}” needs a parameter filter.`)
    for (const [key, values] of filters) {
      const pos = shape.dimensions.indexOf(key)
      if (pos < 0) throw new Error(`Profile “${label}” needs the “${key}” parameter.`)
      const valid = shared.get(key)!
      if (
        !values.length ||
        new Set(values).size !== values.length ||
        values.some((value) => !valid.has(value))
      )
        throw new Error(`Profile “${label}” needs distinct, valid values for “${key}”.`)
      wildcard[pos] &= ~bit
      const mask = masks[pos]
      for (const value of values) mask.set(value, (mask.get(value) ?? 0n) | bit)
      // A single surviving profile can narrow a wide axis to one value.
      // Index its choices in the matrix's declared order.
      const rank = order[pos]
      options[pos].set(
        bit,
        values.filter((v) => rank.has(v)).sort((a, b) => rank.get(a)! - rank.get(b)!),
      )
    }
  }
  // Ignore a profile that cannot match the chosen subset of a later axis
  // before visiting any of the potentially very large preceding subtrees.
  let active = all
  for (const [i, axis] of axes.entries()) {
    let available = 0n
    for (const value of axis.values) {
      const allowed = wildcard[i] | (masks[i].get(value) ?? 0n)
      masks[i].set(value, allowed)
      available |= allowed
    }
    active &= available
  }
  return { masks, active, options }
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
  const profiles = profileIndex(shape, axes, catalog)
  const prior = priorDecisions(base, shape, fill)
  const columns = shape.columns.flatMap((column) => {
    const group = expanded.get(column)
    if (!group) return [column]
    if (!group.length)
      throw new Error('An operation needs at least one expected behavior to expand.')
    return group.map((rule) => 'behavior:' + rule.key)
  })
  if (columns.length > 16_384) throw new Error('A matrix can have at most 16,384 columns.')
  const unresolved = new Map<string, number>()
  const variants: MatrixVariant[] = []
  const old = new Set(base?.variants.map(({ config }) => identity(config)))
  const seen = new Set<string>()
  const skipped = new Map<Exclusion, bigint>()
  let unsupported = 0n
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
  function spend(cost: number) {
    work += cost
    if (work > 2_000_000)
      throw new Error('Too many combinations to preview. Narrow the values or add individual rows.')
  }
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
    const remaining = new Array<bigint>(domain.length + 1)
    remaining[domain.length] = 1n
    for (let i = domain.length - 1; i >= 0; i--)
      remaining[i] = remaining[i + 1] * BigInt(domain[i].length)
    let active = profiles?.active ?? 1n
    if (profiles) {
      for (const [i, values] of domain.entries())
        if (values.length === 1) active &= profiles.masks[i].get(values[0])!
    }
    if (!active) {
      unsupported += remaining[0]
      continue
    }
    function allowed(index: number, matching: bigint) {
      const values = domain[index]
      // Manual picks have already narrowed the active profiles. Every
      // other axis uses the same choices across all seeds in this preview.
      if (!profiles || values.length === 1) return values
      const cache = profiles.options[index]
      const cached = cache.get(matching)
      if (cached) return cached
      spend(values.length)
      const subset = values.filter((value) => matching & profiles.masks[index].get(value)!)
      cache.set(matching, subset)
      return subset
    }
    // Count only supported leaves under an invalid prefix. Memoization
    // collapses repeated suffixes without enumerating their products.
    const counts: Map<bigint, bigint>[] = []
    function supported(index: number, matching: bigint): bigint {
      if (!profiles || index === axes.length) return remaining[index]
      const cache = (counts[index] ??= new Map())
      const cached = cache.get(matching)
      if (cached !== undefined) return cached
      const values = allowed(index, matching)
      spend(values.length)
      let count = 0n
      for (const value of values)
        count += supported(index + 1, matching & profiles.masks[index].get(value)!)
      cache.set(matching, count)
      return count
    }
    const config: Configuration = Object.create(null)
    function visit(index: number, matching: bigint) {
      // Even a grid with no output rows can have a very large product if
      // the final axis rules out every combination. Bound preview work too.
      spend(1 + constraints[index].length)
      for (const { rule, test } of constraints[index]) {
        if (test.every(([key, values]) => values.has(config[key]))) {
          const count = supported(index, matching)
          unsupported += remaining[index] - count
          skipped.set(rule, (skipped.get(rule) ?? 0n) + count)
          return
        }
      }
      if (index < axes.length) {
        const values = allowed(index, matching)
        if (values.length !== domain[index].length)
          unsupported += BigInt(domain[index].length - values.length) * remaining[index + 1]
        for (const value of values) {
          config[axes[index].key] = value
          visit(index + 1, profiles ? matching & profiles.masks[index].get(value)! : matching)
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
          'This selection exceeds 16,384 configurations or 4 MiB. Choose fewer values or add individual rows.',
        )
      variants.push(row)
    }
    visit(0, active)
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
    unsupported,
  }
}
