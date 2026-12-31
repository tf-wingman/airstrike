import { isRawNumber } from '../json'
import type { Value, Values, Variant } from './records'

export function entry(map: Values | undefined, key: string): Value | undefined {
  return map && Object.hasOwn(map, key) ? map[key] : undefined
}

// Keep null, omission and the string "null" distinct in tables and filters.
// Object property order does not change a dimension's identity.
export function literal(value: Value | undefined): string {
  if (value === undefined) return 'Missing'
  return JSON.stringify(value, (_, item) => {
    if (item && typeof item === 'object' && !Array.isArray(item) && !isRawNumber(item)) {
      return Object.fromEntries(Object.entries(item).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0))
    }
    return item
  })
}

export function dimensions(variants: Variant[], group: 'inputs' | 'expected') {
  const names = new Set(variants.flatMap(v => Object.keys(v[group] ?? {})))
  return [...names].map(name => {
    const values = new Set(variants.map(v => literal(entry(v[group], name))))
    return { name, values: [...values] }
  })
}

export function filterVariants(variants: Variant[], filters: Record<string, string>) {
  return variants.filter(v =>
    Object.entries(filters).every(([name, value]) => literal(entry(v.inputs, name)) === value)
  )
}

// Index only recorded variants. A blank cell is not proof of a constraint,
// a failed test or a missing test. Rows can have several independent outcomes.
export function matrix(variants: Variant[], row: string, column: string) {
  const cells = new Map<string, Map<string, Variant[]>>()
  const columns = new Set<string>()
  for (const variant of variants) {
    const r = literal(entry(variant.inputs, row))
    const c = literal(entry(variant.inputs, column))
    const line = cells.get(r) ?? new Map<string, Variant[]>()
    const cell = line.get(c) ?? []
    cell.push(variant)
    line.set(c, cell)
    cells.set(r, line)
    columns.add(c)
  }
  return { rows: [...cells.keys()], columns: [...columns], cells }
}
