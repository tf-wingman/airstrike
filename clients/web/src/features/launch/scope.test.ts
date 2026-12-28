import { expect, it } from 'vitest'
import { sample } from '../execution/tests/sample'
import { invalidScope, maxNumber, maxRows, verifyPreview } from './scope'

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
