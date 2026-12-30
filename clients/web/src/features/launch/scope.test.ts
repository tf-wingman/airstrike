import { expect, it } from 'vitest'
import { sample } from '../execution/tests/sample'
import { initialScope, invalidScope, maxNumber, maxRows, verifyPreview } from './scope'

function selectedRow() {
  const plan = sample().plan
  const variant = { mode: 'safe' }
  const scope = initialScope({ matrix_id: 'access', variant })
  plan.scope = scope
  plan.assignments[0].config = variant
  plan.definition.matrices = [
    {
      key: 'access',
      name: 'Access',
      description: '',
      dimensions: ['mode'],
      columns: ['action:send'],
      values: {},
      variants: [
        { config: variant, cells: { 'action:send': 'required' } },
        { config: { mode: 'fast' }, cells: { 'action:send': 'required' } },
      ],
    },
  ]
  return { plan, variant, scope, matrix: plan.definition.matrices[0] }
}

it('locks the matrix and every selected dimension even if the response echoes a broader scope', () => {
  const { plan, variant, scope } = selectedRow()
  expect(scope.when).toEqual({ mode: ['safe'] })
  expect(verifyPreview(scope, plan, variant)).toBe(plan)
  const changes: Partial<typeof scope>[] = [
    { matrix: undefined },
    { matrix: 'other' },
    { when: {} },
    { when: { mode: ['safe', 'fast'] } },
  ]
  for (const changed of changes)
    expect(() =>
      verifyPreview(scope, { ...plan, scope: { ...scope, ...changed } }, variant),
    ).toThrow('scope')
  plan.assignments[0].config = { mode: 'fast' }
  expect(() => verifyPreview(scope, plan, variant)).toThrow('outside')
})

it('launches exact product coordinates and rejects excluded or unticked assignments', () => {
  const { plan, scope, variant, matrix } = selectedRow()
  plan.definition.dimensions = [
    { key: 'mode', name: 'Mode', values: ['safe', 'fast', 'invalid', 'extra'] },
  ]
  matrix.variants = []
  matrix.profiles = [{ name: 'Review', when: { mode: ['safe', 'fast', 'invalid'] } }]
  matrix.product = {
    default: 'required',
    overrides: [{ config: { mode: 'fast' }, cells: { 'action:send': { intent: 'off' } } }],
  }
  plan.definition.exclusions = [
    { key: 'x', when: { mode: ['invalid'] }, invalid: true, reason: 'Unsupported' },
  ]
  expect(invalidScope(scope, plan.definition, variant)).toBe('')
  expect(verifyPreview(scope, plan, variant)).toBe(plan)
  plan.scope = { ...scope, when: {} }
  for (const mode of ['invalid', 'extra', 'missing', 'fast']) {
    plan.assignments[0].config = { mode }
    expect(() => verifyPreview(plan.scope, plan)).toThrow('outside')
  }
})

it('rejects a retired matrix, a changed row or a lost filter before preview and start', () => {
  const { plan, variant, scope, matrix } = selectedRow()
  const { definition } = plan
  expect(invalidScope({ ...scope, matrix: undefined }, definition, variant)).toContain('matrix')
  expect(invalidScope({ ...scope, when: {} }, definition, variant)).toContain('row')
  expect(invalidScope({ ...scope, slice: { rows: 2, number: 1 } }, definition, variant)).toContain(
    'row',
  )
  matrix.dimensions.push('platform')
  expect(invalidScope(scope, definition, variant)).toContain('row')
  matrix.dimensions.pop()
  matrix.variants[0].cells['action:send'] = 'off'
  expect(() => verifyPreview(scope, plan, variant)).toThrow('no ticked cells')
  expect(() =>
    verifyPreview({ ...scope, when: {} }, { ...plan, scope: { ...scope, when: {} } }),
  ).toThrow('outside')
  matrix.variants.shift()
  expect(() => verifyPreview(scope, plan, variant)).toThrow('row')
  definition.matrices = []
  expect(invalidScope(scope, definition)).toContain('matrix')
  expect(() => verifyPreview(scope, plan)).toThrow('matrix')
})

it('preserves an exact dimensionless row but rejects it after a dimension is added', () => {
  const { plan, matrix } = selectedRow()
  const scope = initialScope({ matrix_id: 'access', variant: {} })
  matrix.dimensions = []
  matrix.variants = [{ config: {}, cells: { 'action:send': 'required' } }]
  expect(invalidScope(scope, plan.definition, {})).toBe('')
  matrix.dimensions.push('format')
  expect(invalidScope(scope, plan.definition, {})).toContain('row')
})

function sliced() {
  const plan = sample().plan
  plan.scope.slice = { number: 3, rows: 64 }
  plan.configuration_range = { first: 129, last: 130, total: 130, slices: 3 }
  return plan
}

it('accepts sorted selectors and the inclusive final slice returned by the planner', () => {
  const plan = sliced()
  plan.scope.cases = ['a', 'b']
  plan.scope.when = { os: ['a', 'z'], mode: ['1'] }
  const draft = { ...plan.scope, cases: ['b', 'a'], when: { mode: ['1'], os: ['z', 'a'] } }
  expect(verifyPreview(draft, plan)).toBe(plan)
  expect(draft.cases).toEqual(['b', 'a'])
  expect(() => verifyPreview({ ...draft, when: { os: ['z'] } }, plan)).toThrow('scope')
})

it('rejects a missing slice, unexpected range or incorrect boundaries', () => {
  const plan = sliced()
  const draft = { ...plan.scope }
  expect(() => verifyPreview({ ...draft, slice: undefined }, plan)).toThrow('scope')
  expect(() => verifyPreview(draft, { ...plan, configuration_range: undefined })).toThrow('rows')
  for (const part of [{ first: 128 }, { last: 131 }, { slices: 4 }, { total: 128 }]) {
    expect(() =>
      verifyPreview(draft, {
        ...plan,
        configuration_range: { ...plan.configuration_range!, ...part },
      }),
    ).toThrow('rows')
  }
})

it('uses the inherited policy and requires explicit override of Pairwise', () => {
  const { scope, definition } = sliced()
  definition.campaigns.push({
    key: 'smoke',
    policy: 'pairwise',
    retired: false,
    name: 'Smoke',
    description: '',
    when: {},
    cases: [],
    behaviors: [],
  })
  expect(invalidScope(scope, definition)).toContain('Pairwise')
  expect(invalidScope({ ...scope, policy: 'risk' }, definition)).toBe('')
  expect(invalidScope({ ...scope, slice: undefined }, definition)).toBe('')
})

it('validates both numeric boundaries and empty or fractional values', () => {
  const { scope, definition } = sliced()
  const invalid = (number: number, rows: number) =>
    invalidScope({ ...scope, slice: { number, rows } }, definition)
  expect(invalid(1, 1)).toBe('')
  expect(invalid(maxNumber, maxRows)).toBe('')
  for (const n of [0, -1, NaN, 1.5]) {
    expect(invalid(n, 64)).toContain('slice number')
    expect(invalid(1, n)).toContain('rows per slice')
  }
  expect(invalid(maxNumber + 1, 1)).toContain('slice number')
  expect(invalid(1, maxRows + 1)).toContain('rows per slice')
})
