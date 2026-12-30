import type { Cell, Definition, Disposition, Obligation, Verdict } from '../../generated'

export type Fact = Obligation & { result?: Cell }
type Configuration = Obligation['config']
export type Marker =
  Verdict | Exclude<Disposition, 'selected'> | 'mapped' | 'unavailable' | 'partial' | 'empty'

export const markerLabels: Record<Marker, string> = {
  fail: 'Fail',
  running: 'Running',
  pass: 'Pass',
  error: 'Error',
  blocked: 'Blocked',
  inconclusive: 'Inconclusive',
  unavailable: 'Result unavailable',
  partial: 'Partial',
  not_run: 'Not run',
  mapped: 'Mapped',
  missing: 'Missing case',
  unspecified: 'Unspecified',
  not_applicable: 'Not applicable',
  excluded: 'Excluded',
  unselected: 'Unselected',
  invalid: 'Invalid',
  empty: 'No selection',
}

export function attachResults(obligations: Obligation[], results?: Cell[]): Fact[] {
  const byKey = new Map(results?.map((cell) => [cell.obligation, cell]))
  return obligations.map((obligation) => ({ ...obligation, result: byKey.get(obligation.key) }))
}

export function stateOf(fact: Fact, frozen: boolean): Marker {
  if (fact.disposition !== 'selected') return fact.disposition
  if (!frozen) return 'mapped'
  return fact.result?.verdict ?? 'unavailable'
}

export function summarize(facts: Fact[], frozen: boolean) {
  const counts = new Map<Marker, number>()
  let active = false
  let selected = 0
  for (const fact of facts) {
    const state = stateOf(fact, frozen)
    counts.set(state, (counts.get(state) ?? 0) + 1)
    if (fact.disposition === 'selected') {
      selected++
      if (frozen && (fact.result?.active || state === 'running')) active = true
    }
  }
  function dominant(): Marker {
    if (!frozen) {
      if (counts.has('missing')) return 'missing'
      if (counts.has('unspecified')) return 'unspecified'
      if (selected) return 'mapped'
    }
    if (!selected) return counts.size === 1 ? [...counts.keys()][0] : 'empty'
    if (counts.has('fail')) return 'fail'
    if (active) return 'running'
    for (const state of [
      'pass',
      'not_run',
      'error',
      'blocked',
      'inconclusive',
      'unavailable',
    ] as const) {
      if (counts.get(state) === selected) return state
    }
    return 'partial'
  }
  const state = dominant()
  const breakdown = Array.from(
    counts,
    ([status, count]) => `${count} ${markerLabels[status].toLowerCase()}`,
  ).join(', ')
  return { state, active, selected, counts, breakdown }
}

export function configLabel(config: Configuration) {
  return (
    Object.entries(config)
      .map(([key, value]) => `${key}=${value}`)
      .join(' · ') || 'Default'
  )
}

export type GridView = {
  axis: Axis
  dimension: string
  query: string
  state: string
  page: number
  columnPage: number
}

export type Selection = {
  matrix?: string
  view?: GridView
  behavior?: string
  action?: string
  configuration?: Configuration
}

export function readSelection(value: string): Selection | null {
  if (!value.startsWith('{')) return { behavior: value }
  try {
    const data: Selection = JSON.parse(value)
    if (data.matrix !== undefined && !isMatrixKey(data.matrix)) return null
    if (data.behavior !== undefined && typeof data.behavior !== 'string') return null
    if (data.action !== undefined && typeof data.action !== 'string') return null
    if (!data.behavior && !data.action) return null
    const view = data.view
    if (
      view !== undefined &&
      (!view ||
        !['action', 'behavior'].includes(view.axis) ||
        typeof view.dimension !== 'string' ||
        typeof view.query !== 'string' ||
        (view.state !== '' &&
          (typeof view.state !== 'string' || !Object.hasOwn(markerLabels, view.state))) ||
        ![view.page, view.columnPage].every((n) => Number.isSafeInteger(n) && n >= 0))
    )
      return null
    const config = data.configuration
    if (
      config !== undefined &&
      (!config ||
        typeof config !== 'object' ||
        Array.isArray(config) ||
        !Object.values(config).every((v) => typeof v === 'string'))
    )
      return null
    return data
  } catch {
    return null
  }
}

export function isMatrixKey(key: unknown): key is string {
  return typeof key === 'string' && /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$/.test(key)
}

export function matchingFacts(facts: Fact[], selection: Selection) {
  const entries = Object.entries(selection.configuration ?? {})
  return facts.filter(
    (fact) =>
      (!selection.action || fact.action === selection.action) &&
      (!selection.behavior || fact.behavior === selection.behavior) &&
      // A named variant has an exact shape. The legacy grouped grid
      // intentionally accepts partial configuration filters.
      (!selection.matrix ||
        !selection.configuration ||
        Object.keys(fact.config).length === entries.length) &&
      entries.every(
        ([key, value]) => Object.hasOwn(fact.config, key) && fact.config[key] === value,
      ),
  )
}

export type Axis = 'action' | 'behavior'
// An undeclared behavior has no key. Keep each action's gap separate from
// other gaps and from ordinary behavior keys in the expanded view.
const gapKey = (action: string) => '~' + action

type Column = { key: string; name: string; group?: string; selection: Selection }

export function columnsFor(definition: Definition, axis: Axis): Column[] {
  if (axis === 'action')
    return definition.actions.map((item) => ({
      key: item.key,
      name: item.name || item.key,
      selection: { action: item.key },
    }))
  const byAction = new Map<string, Column[]>()
  for (const item of definition.behaviors) {
    const columns = byAction.get(item.action) ?? []
    columns.push({ key: item.key, name: item.name || item.key, selection: { behavior: item.key } })
    byAction.set(item.action, columns)
  }
  return definition.actions.flatMap((item) => {
    const group = item.name || item.key
    const columns = byAction.get(item.key)
    return columns
      ? columns.map((column) => ({ ...column, group }))
      : [
          {
            key: gapKey(item.key),
            name: 'No expected behavior',
            group,
            selection: { action: item.key },
          },
        ]
  })
}

export type MatrixRow = { key: string; config: Configuration; columns: Map<string, Fact[]> }

// Keep the backend's obligation as the unit of account across every pivot.
// Filter entire rows after grouping so a hidden check cannot turn a mixed cell green.
export function groupRows(facts: Fact[], axis: Axis, dimension: string) {
  const rows = new Map<string, MatrixRow>()
  for (const fact of facts) {
    const config =
      dimension && Object.hasOwn(fact.config, dimension)
        ? { [dimension]: fact.config[dimension] }
        : fact.config
    const key = JSON.stringify(Object.entries(config).sort(([a], [b]) => a.localeCompare(b)))
    const row = rows.get(key) ?? { key, config, columns: new Map<string, Fact[]>() }
    const column = fact[axis] || gapKey(fact.action)
    const cell = row.columns.get(column) ?? []
    cell.push(fact)
    row.columns.set(column, cell)
    rows.set(key, row)
  }
  return Array.from(rows.values())
}
