import type { Cell, Disposition, Obligation, Verdict } from '../../generated'

export type Fact = Obligation & { result?: Cell }
type Configuration = Obligation['config']
type Marker =
  Verdict | Exclude<Disposition, 'selected'> | 'mapped' | 'unavailable' | 'partial' | 'empty'

export const markers: Record<Marker, { symbol: string; label: string; tone: string }> = {
  fail: { symbol: '×', label: 'Fail', tone: 'danger' },
  running: { symbol: '▶', label: 'Running', tone: 'info' },
  pass: { symbol: '✓', label: 'Pass', tone: 'success' },
  error: { symbol: '!', label: 'Error', tone: 'warning' },
  blocked: { symbol: '!', label: 'Blocked', tone: 'warning' },
  inconclusive: { symbol: '!', label: 'Inconclusive', tone: 'warning' },
  unavailable: { symbol: '!', label: 'Result unavailable', tone: 'warning' },
  partial: { symbol: '!', label: 'Partial', tone: 'warning' },
  not_run: { symbol: '○', label: 'Not run', tone: 'unstarted' },
  mapped: { symbol: '·', label: 'Mapped', tone: 'mapped' },
  missing: { symbol: '–', label: 'Missing case', tone: 'gap' },
  unspecified: { symbol: '–', label: 'Unspecified', tone: 'gap' },
  not_applicable: { symbol: '–', label: 'Not applicable', tone: 'neutral' },
  excluded: { symbol: '–', label: 'Excluded', tone: 'neutral' },
  unselected: { symbol: '–', label: 'Unselected', tone: 'neutral' },
  invalid: { symbol: '–', label: 'Invalid', tone: 'neutral' },
  empty: { symbol: '–', label: 'No selection', tone: 'neutral' },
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
    ([status, count]) => `${count} ${markers[status].label.toLowerCase()}`,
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

export type Selection = {
  behavior?: string
  action?: string
  configuration?: Configuration
}

export function readSelection(value: string): Selection | null {
  if (!value.startsWith('{')) return { behavior: value }
  try {
    const data: Selection = JSON.parse(value)
    if (data.behavior !== undefined && typeof data.behavior !== 'string') return null
    if (data.action !== undefined && typeof data.action !== 'string') return null
    if (!data.behavior && !data.action) return null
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

export function matchingFacts(facts: Fact[], selection: Selection) {
  const entries = Object.entries(selection.configuration ?? {})
  return facts.filter(
    (fact) =>
      (!selection.action || fact.action === selection.action) &&
      (!selection.behavior || fact.behavior === selection.behavior) &&
      entries.every(
        ([key, value]) => Object.hasOwn(fact.config, key) && fact.config[key] === value,
      ),
  )
}

export type Axis = 'action' | 'behavior'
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
    const column = fact[axis]
    const cell = row.columns.get(column) ?? []
    cell.push(fact)
    row.columns.set(column, cell)
    rows.set(key, row)
  }
  return Array.from(rows.values())
}
