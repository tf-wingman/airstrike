import type { Coverage, Definition, LaunchScope, Plan } from '../../generated'

export const maxNumber = 4294967295
export const maxRows = 16384

export function effectivePolicy(scope: LaunchScope, definition: Definition): Coverage {
  return (
    scope.policy ??
    definition.campaigns.find((item) => item.key === scope.campaign)?.policy ??
    'exhaustive'
  )
}

export function invalidScope(scope: LaunchScope, definition: Definition) {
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

export function verifyPreview(draft: LaunchScope, plan: Plan) {
  if (identity(plan.scope) !== identity(draft))
    throw new Error('The preview changed the requested scope. Refresh the plan before starting.')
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
