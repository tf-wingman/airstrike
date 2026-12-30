import type {
  Assignment,
  CommandRoute,
  Definition,
  Labels,
  ProductCaseLink,
  Run,
  SpecMatrix,
  TestCase,
} from '../../generated'
import { keyPattern } from './declarations'
import { matchesExpectation, matchesFilters, productLookup } from './product'
export { matchesFilters } from './product'

// A case can have several jobs in a single run. Resolve the exact assignment
// when following a check, while keeping ordinary run links short and valid.
export function caseLink(run: Run, assignment?: Assignment): string {
  if (
    !assignment ||
    !run.plan.assignments.some(
      (item) => item.case === assignment.case && item.key !== assignment.key,
    )
  )
    return run.id
  return JSON.stringify({ run: run.id, assignment: assignment.key })
}

export function readCaseLink(raw?: string): { run?: string; assignment?: string } | null {
  if (!raw || !raw.startsWith('{')) return { run: raw }
  try {
    const { run, assignment } = JSON.parse(raw)
    if (typeof run === 'string' && run && typeof assignment === 'string' && assignment)
      return { run, assignment }
  } catch {
    return null
  }
  return null
}

export type CaseFilter = {
  matrix: string
  action?: string
  behavior?: string
  configuration?: Labels
}

export function readCaseFilter(raw: string): CaseFilter | null {
  try {
    const { matrix, action, behavior, configuration } = JSON.parse(raw)
    if (!matrix || typeof matrix !== 'string') return null
    for (const key of [action, behavior])
      if (key !== undefined && (!key || typeof key !== 'string')) return null
    if (
      configuration !== undefined &&
      (!configuration ||
        typeof configuration !== 'object' ||
        Array.isArray(configuration) ||
        !Object.values(configuration).every((value) => typeof value === 'string'))
    )
      return null
    return { matrix, action, behavior, configuration }
  } catch {
    return null
  }
}

// Preview the same single fixed binding the planner requires. Never use
// declaration order to break a tie or interpolate a configuration value.
const commandKey = new RegExp('^' + keyPattern + '$')
export function commandFor(routes: CommandRoute[], config: Labels): string | undefined {
  let selected: string | undefined
  for (const { command, when } of routes) {
    if (!matchesFilters(when, config)) continue
    if (selected !== undefined || !Object.keys(when).length || !commandKey.test(command))
      return undefined
    selected = command
  }
  return selected
}

export function matchesCase(test: TestCase, config: Labels) {
  return (
    matchesFilters(test.when, config) &&
    (!Object.hasOwn(config, 'host') || !test.hosts.length || test.hosts.includes(config.host))
  )
}

export type CaseMatrix = {
  matrix: SpecMatrix
  // A single matching variant can link straight to the cell. A shared
  // implementation links to the behavior across all matching variants.
  checks: Map<string, Labels | undefined>
}

// This is a definition index. Keep disabled cases and unticked cells linked
// for inspection even though the planner omits them from execution.
export function caseMatrixIndex(definition: Definition, resolved: ProductCaseLink[] = []) {
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  const products = new Map<string, ReturnType<typeof productLookup>>()
  const checked = new Map(
    resolved.map((link) => [JSON.stringify([link.case, link.matrix, link.behavior]), link]),
  )
  const columns = new Map<string, SpecMatrix[]>()
  for (const matrix of definition.matrices ?? []) {
    for (const key of matrix.columns) {
      const entries = columns.get(key) ?? []
      entries.push(matrix)
      columns.set(key, entries)
    }
  }
  return (
    test: TestCase,
    scope?: Partial<CaseFilter> & { requiredOnly?: boolean },
  ): CaseMatrix[] => {
    const links = new Map<string, CaseMatrix>()
    const exact = scope?.configuration
    for (const key of new Set(test.steps.flatMap((step) => step.behaviors))) {
      const behavior = behaviors.get(key)
      if (!behavior || (scope?.behavior && scope.behavior !== key)) continue
      if (scope?.action && scope.action !== behavior.action) continue
      for (const column of ['action:' + behavior.action, 'behavior:' + key]) {
        for (const matrix of columns.get(column) ?? []) {
          if (scope?.matrix && scope.matrix !== matrix.key) continue
          if (exact && Object.keys(exact).length !== matrix.dimensions.length) continue
          if (matrix.product) {
            const link = links.get(matrix.key) ?? { matrix, checks: new Map() }
            if (exact) {
              if (!products.has(matrix.key))
                products.set(matrix.key, productLookup(definition, matrix))
              const row = products.get(matrix.key)?.row(exact)
              if (!row || !matchesCase(test, exact) || !matchesFilters(behavior.when, exact))
                continue
              const intent = row.intent(column)
              const expected = row.expected(column)
              if (intent === 'not_applicable' || (scope?.requiredOnly && intent !== 'required'))
                continue
              if (expected && !matchesExpectation(expected, key)) continue
              link.checks.set(key, exact)
            } else {
              const match = checked.get(JSON.stringify([test.key, matrix.key, key]))
              if (!match || scope?.requiredOnly) continue
              link.checks.set(key, match.config)
            }
            links.set(matrix.key, link)
            continue
          }
          for (const { config, cells } of matrix.variants) {
            if (cells[column] === 'not_applicable') continue
            if (scope?.requiredOnly && cells[column] !== 'required') continue
            if (exact && !matrix.dimensions.every((d) => config[d] === exact[d])) continue
            if (!matchesCase(test, config) || !matchesFilters(behavior.when, config)) continue
            const link = links.get(matrix.key) ?? { matrix, checks: new Map() }
            if (link.checks.has(key)) {
              link.checks.set(key, undefined)
              break
            }
            link.checks.set(key, config)
            links.set(matrix.key, link)
            if (exact) break
          }
        }
      }
    }
    return [...links.values()]
  }
}
