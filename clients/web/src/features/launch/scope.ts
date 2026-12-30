import type { Coverage, Definition, Labels, LaunchScope, Plan } from '../../generated'
import type { Selection } from '../../workspace'
import { matchesFilters } from '../matrix/case-link'
import { productLookup } from '../matrix/product'
import { rowKey } from '../matrix/sheet'

export const maxNumber = 4294967295
export const maxRows = 16384

export function initialScope(selection: Selection): LaunchScope {
  const { matrix_id, variant } = selection
  return {
    ...(matrix_id !== undefined && { matrix: matrix_id }),
    campaign: selection.campaign_id ?? '',
    host: selection.host_id ?? variant?.host ?? '',
    cases: selection.case_id ? [selection.case_id] : [],
    behaviors: [],
    when: Object.fromEntries(Object.entries(variant ?? {}).map(([key, value]) => [key, [value]])),
    policy: null,
    seed: 0,
  }
}

export function effectivePolicy(scope: LaunchScope, definition: Definition): Coverage {
  return (
    scope.policy ??
    definition.campaigns.find((item) => item.key === scope.campaign)?.policy ??
    'exhaustive'
  )
}

function invalidMatrix(scope: LaunchScope, definition: Definition, variant?: Labels) {
  if (scope.matrix === undefined && !variant) return ''
  const matrix = definition.matrices?.find((m) => m.key === scope.matrix)
  if (!matrix) return 'The selected matrix is no longer available. Reopen the saved matrix.'
  if (scope.host && !definition.hosts.some((h) => h.key === scope.host && h.test && !h.disabled))
    return 'The selected test Host is unavailable. Review the saved matrix and Host inventory.'
  if (!variant) return ''

  // A changed axis must never turn a previously exact row into a broader filter.
  const key = rowKey(matrix.dimensions, variant)
  const virtual = productLookup(definition, matrix)?.row(variant)
  const row =
    key !== undefined &&
    matrix.variants.find((item) => rowKey(matrix.dimensions, item.config) === key)
  if (
    (!row && !virtual) ||
    scope.slice ||
    Object.keys(scope.when).length !== matrix.dimensions.length ||
    matrix.dimensions.some((d) => scope.when[d]?.length !== 1 || scope.when[d][0] !== variant[d]) ||
    (variant.host !== undefined && scope.host !== variant.host)
  )
    return 'The selected row changed. Reopen the saved matrix and choose a row again.'
  if (!(virtual ? virtual.required() : row && Object.values(row.cells).includes('required')))
    return 'This row has no ticked cells. Tick at least one cell and save the matrix.'
  return ''
}

export function invalidScope(scope: LaunchScope, definition: Definition, variant?: Labels) {
  const issue = invalidMatrix(scope, definition, variant)
  if (issue) return issue
  const { seed, slice } = scope
  if (!Number.isInteger(seed) || seed < 0 || seed > maxNumber)
    return 'Choose a whole selection seed from 0 to 4,294,967,295.'
  if (!slice) return ''
  if (effectivePolicy(scope, definition) === 'pairwise')
    return 'Pairwise coverage needs the entire filtered grid. Choose a different coverage policy or explicitly remove the slice.'
  if (!Number.isInteger(slice.number) || slice.number < 1 || slice.number > maxNumber)
    return 'Choose a whole slice number from 1 to 4,294,967,295.'
  if (!Number.isInteger(slice.rows) || slice.rows < 1 || slice.rows > maxRows)
    return 'Choose a whole number of rows per slice from 1 to 16,384.'
  return ''
}

// The planner sorts unordered selector lists and filter keys in its frozen scope.
function identity(scope: LaunchScope) {
  return JSON.stringify([
    scope.matrix,
    scope.campaign,
    scope.host,
    scope.policy,
    scope.seed,
    [...scope.cases].sort(),
    [...scope.behaviors].sort(),
    Object.keys(scope.when)
      .sort()
      .map((key) => [key, [...scope.when[key]].sort()]),
    scope.slice?.number,
    scope.slice?.rows,
  ])
}

export function verifyPreview(draft: LaunchScope, plan: Plan, variant?: Labels) {
  if (identity(plan.scope) !== identity(draft))
    throw new Error('The preview changed the requested scope. Refresh the plan before starting.')
  const issue = invalidMatrix(draft, plan.definition, variant)
  if (issue) throw new Error(issue)
  const matrix = plan.definition.matrices?.find((m) => m.key === draft.matrix)
  if (matrix) {
    const product = productLookup(plan.definition, matrix)
    const rows = new Set(
      matrix.variants
        .filter((row) => Object.values(row.cells).includes('required'))
        .map((row) => rowKey(matrix.dimensions, row.config)),
    )
    for (const job of plan.assignments) {
      const key = rowKey(matrix.dimensions, job.config)
      const host = draft.host || job.config.host
      if (
        key === undefined ||
        !(product ? product.row(job.config)?.required() : rows.has(key)) ||
        !matchesFilters(draft.when, job.config) ||
        (host && job.config.host && job.config.host !== host) ||
        (host && job.hosts.some((candidate) => candidate !== host))
      )
        throw new Error('The preview includes a job outside the selected matrix rows.')
    }
  }
  const slice = draft.slice
  const range = plan.configuration_range
  if (!slice && !range) return plan
  if (
    !slice ||
    !range ||
    !Number.isSafeInteger(range.total) ||
    range.total < 1 ||
    range.slices !== Math.ceil(range.total / slice.rows) ||
    range.slices > maxNumber ||
    slice.number > range.slices ||
    range.first !== (slice.number - 1) * slice.rows + 1 ||
    range.last !== Math.min(slice.number * slice.rows, range.total)
  )
    throw new Error(
      'The preview did not confirm the requested configuration rows. Refresh the plan before starting.',
    )
  return plan
}
