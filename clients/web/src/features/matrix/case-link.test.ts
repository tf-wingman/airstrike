import { expect, it } from 'vitest'
import type { MatrixVariant, SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { caseMatrixIndex, commandFor, readCaseFilter } from './case-link'

it('resolves one literal, unambiguous command for a variant with no fallback', () => {
  const routes = [
    { command: 'write-fast', when: { mode: ['fast'], host: ['one'] } },
    { command: 'write-safe', when: { mode: ['safe'], host: ['one', 'two'] } },
  ]
  const row = { mode: 'safe', host: 'two', extra: 'x' }
  expect(commandFor(routes, row)).toBe('write-safe')
  expect(commandFor(routes, { mode: 'safe' })).toBeUndefined()
  expect(commandFor(routes, { ...row, mode: 'fast' })).toBeUndefined()
  expect(
    commandFor([...routes, { command: 'other', when: { mode: ['safe'] } }], row),
  ).toBeUndefined()
  expect(commandFor([{ command: 'fallback', when: {} }], row)).toBeUndefined()
  expect(commandFor([{ command: '{{mode}}', when: { mode: ['safe'] } }], row)).toBeUndefined()
})

const first: MatrixVariant = {
  config: { mode: 'safe', host: 'one' },
  cells: { 'action:read': 'off' },
}
const second: MatrixVariant = {
  config: { mode: 'fast', host: 'two' },
  cells: { 'action:read': 'required' },
}
const matrix: SpecMatrix = {
  key: 'access',
  name: 'Access',
  description: '',
  dimensions: ['host', 'mode'],
  values: {},
  columns: ['action:read'],
  variants: [first, second],
}

it('links disabled cases to unticked cells but skips inapplicable rows', () => {
  const { definition } = preparedRun().plan
  definition.matrices = [matrix]
  const find = caseMatrixIndex(definition)
  const test = { ...definition.cases[0], disabled: true, hosts: ['one'] }
  expect(find(test)[0].checks.get('denied')).toEqual(first.config)
  expect(find({ ...test, when: { mode: ['fast'] } })).toEqual([])
  expect(find({ ...test, hosts: [] })[0].checks.get('denied')).toBeUndefined()
  const excluded = { ...first, cells: { 'action:read': 'not_applicable' as const } }
  const index = caseMatrixIndex({ ...definition, matrices: [{ ...matrix, variants: [excluded] }] })
  expect(index(test)).toEqual([])
})

it('resolves a behavior in two tables and matches only the exact scoped variant', () => {
  const { definition } = preparedRun().plan
  definition.behaviors[0].when = { mode: ['safe'] }
  definition.matrices = [
    matrix,
    { ...matrix, key: 'reader', columns: ['behavior:denied'], variants: [{ ...first, cells: {} }] },
  ]
  const find = caseMatrixIndex(definition)
  const test = definition.cases[0]
  expect(find(test).map((link) => link.matrix.key)).toEqual(['access', 'reader'])
  const scope = { matrix: 'reader', behavior: 'denied', configuration: first.config }
  expect(find(test, scope)[0].checks.get('denied')).toEqual(first.config)
  expect(find(test, { ...scope, action: 'write' })).toEqual([])
  expect(find(test, { ...scope, behavior: 'other' })).toEqual([])
  expect(find(test, { ...scope, configuration: { mode: 'safe' } })).toEqual([])
  expect(find(test, { ...scope, matrix: 'access', configuration: second.config })).toEqual([])
})

it('rejects invalid filter links instead of silently widening them', () => {
  const scope = { matrix: 'access', action: 'read', configuration: first.config }
  expect(readCaseFilter(JSON.stringify(scope))).toEqual(scope)
  for (const raw of [
    '{',
    '{}',
    'null',
    '{"matrix":"a","configuration":[]}',
    '{"matrix":"a","behavior":2}',
  ])
    expect(readCaseFilter(raw)).toBeNull()
})

it('uses product links for unscoped cases and rechecks exact frozen assignments', () => {
  const { definition } = preparedRun().plan
  const config = { mode: 'safe' }
  const test = definition.cases[0]
  const product: SpecMatrix = {
    ...matrix,
    dimensions: ['mode'],
    variants: [],
    product: { default: 'required' },
  }
  definition.matrices = [product]
  const find = caseMatrixIndex(definition, [
    { matrix: matrix.key, case: test.key, behavior: 'denied', config },
  ])
  expect(find(test)[0].checks.get('denied')).toEqual(config)
  expect(find(test, { configuration: config, requiredOnly: true })[0].checks.get('denied')).toEqual(
    config,
  )
  expect(find(test, { configuration: { mode: 'unlisted' } })).toEqual([])
  product.product!.overrides = [
    { config, cells: { 'action:read': { expected: { text: 'Review manually' } } } },
  ]
  expect(caseMatrixIndex(definition)(test, { configuration: config })).toEqual([])
  product.product!.overrides = [{ config, cells: { 'action:read': { intent: 'off' } } }]
  expect(caseMatrixIndex(definition)(test, { configuration: config, requiredOnly: true })).toEqual(
    [],
  )
  expect(caseMatrixIndex(definition)(test, { configuration: config })).toHaveLength(1)
})
