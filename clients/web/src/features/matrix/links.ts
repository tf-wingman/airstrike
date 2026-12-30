import type { Definition, LaunchScope, Run, SpecMatrix } from '../../generated'
import { isMatrixKey, readSelection, type Selection } from './projection'
import { rowKey, sheetResults } from './sheet'
import { matchesExpectation, productLookup } from './product'

export type Scope = Pick<LaunchScope, 'when' | 'cases' | 'behaviors'>
export type MatrixLink = { matrix?: string; scope?: Scope; selection?: Selection }

function strings(value: unknown) {
  return Array.isArray(value) && value.every((item) => typeof item === 'string')
}

export function readLink(value?: string): MatrixLink | null {
  if (!value) return {}
  if (!value.startsWith('{')) return { selection: { behavior: value } }
  try {
    const { matrix, scope, action, behavior } = JSON.parse(value)
    if (matrix !== undefined) {
      if (!isMatrixKey(matrix) || scope !== undefined) return null
      if (action === undefined && behavior === undefined) return { matrix }
    }
    if (scope !== undefined) {
      if (
        !scope ||
        !strings(scope.cases) ||
        !strings(scope.behaviors) ||
        !scope.when ||
        typeof scope.when !== 'object' ||
        Array.isArray(scope.when) ||
        !Object.values(scope.when).every(strings)
      )
        return null
      if (action === undefined && behavior === undefined) return { scope }
    }
    const selection = readSelection(value)
    return selection ? { matrix, selection, scope } : null
  } catch {
    return null
  }
}

export function resolveMatrix(
  definition: Definition,
  key?: string,
  selection?: Selection,
  run?: Run,
) {
  const matrices = definition.matrices ?? []
  if (key) return matrices.find((m) => m.key === key)
  if (!matrices.length) return
  if (run?.plan.scope.matrix) return matrices.find((m) => m.key === run.plan.scope.matrix)
  // Carry older links into a named sheet only when it contains the same
  // requirement. Partial pivots remain available in the legacy grid.
  if (selection) {
    const action =
      selection.action ?? definition.behaviors.find((b) => b.key === selection.behavior)?.action
    return matrices.find((m) => {
      const columns = [
        selection.behavior && 'behavior:' + selection.behavior,
        action && 'action:' + action,
      ]
      const variant = selection.configuration
      if (m.product) {
        const product = productLookup(definition, m)!
        if (!variant) return columns.some((column) => column && product.columns.has(column))
        return productCell(definition, m, selection, product)?.intent === 'required'
      }
      const wanted = variant && rowKey(m.dimensions, variant)
      return m.variants.some(
        (v) =>
          (!variant || (wanted !== undefined && rowKey(m.dimensions, v.config) === wanted)) &&
          columns.some((column) => column && v.cells[column] === 'required'),
      )
    })
  }
  if (run) {
    const selected = run.plan.obligations.filter((item) => item.disposition === 'selected')
    if (selected.length)
      return (
        matrices.find((m) => {
          const product = productLookup(definition, m)
          if (!product) return sheetResults(definition, m, selected, true).size
          return selected.some((fact) => {
            const row = product.row(fact.config)
            return (
              row &&
              ['behavior:' + fact.behavior, 'action:' + fact.action].some((key) => {
                if (!product.columns.has(key) || row.intent(key) !== 'required') return false
                const expected = row.expected(key)
                return !expected || matchesExpectation(expected, fact.behavior)
              })
            )
          })
        }) ?? matrices[0]
      )
  }
  return matrices[0]
}

// The inspector and chat must refer to the same exact cell, including
// behaviors grouped under an action column.
export function resolveColumn(definition: Definition, matrix: SpecMatrix, selection: Selection) {
  if (selection.matrix && selection.matrix !== matrix.key) return
  const behavior = definition.behaviors.find((b) => b.key === selection.behavior)
  if (selection.behavior !== undefined && !behavior) return
  if (behavior && selection.action !== undefined && behavior.action !== selection.action) return
  const action = behavior?.action ?? selection.action
  if (!action) return
  const explicit = 'behavior:' + behavior?.key
  const column = behavior && matrix.columns.includes(explicit) ? explicit : 'action:' + action
  return matrix.columns.includes(column) ? column : undefined
}

export function productCell(
  definition: Definition,
  matrix: SpecMatrix,
  selection: Selection,
  product = productLookup(definition, matrix),
) {
  const config = selection.configuration
  const column = resolveColumn(definition, matrix, selection)
  if (!config || !column) return
  const row = product?.row(config)
  if (!row) return
  const expected = row.expected(column)
  if (
    selection.behavior &&
    column.startsWith('action:') &&
    expected &&
    !matchesExpectation(expected, selection.behavior)
  )
    return
  return { config, column, intent: row.intent(column) }
}

export function resolveCell(definition: Definition, matrix: SpecMatrix, selection: Selection) {
  const column = resolveColumn(definition, matrix, selection)
  if (!selection.configuration || !column) return
  const key = rowKey(matrix.dimensions, selection.configuration)
  if (key === undefined) return
  const index = matrix.variants.findIndex((row) => rowKey(matrix.dimensions, row.config) === key)
  if (index < 0) return
  return { index, column }
}
