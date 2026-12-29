import { expect, it } from 'vitest'
import { preparedRun } from './__tests__/run'
import { disabledCaseLookup } from './disabled'

it('recognizes disabled implementations only for matching missing variants', () => {
  const { definition, obligations } = preparedRun().plan
  const fact = { ...obligations[0], disposition: 'missing' as const }
  const test = definition.cases[0]
  expect(disabledCaseLookup(definition)(fact)).toBe(false)
  definition.cases.push({
    ...test,
    key: 'pending',
    disabled: true,
    hosts: ['first'],
    when: { mode: ['safe'] },
  })
  const hasDisabledCase = disabledCaseLookup(definition)
  expect(hasDisabledCase(fact)).toBe(true)
  expect(disabledCaseLookup(definition, 'second')(fact)).toBe(false)
  expect(hasDisabledCase({ ...fact, config: { mode: 'safe', host: 'first' } })).toBe(true)
  expect(hasDisabledCase({ ...fact, config: { mode: 'fast', host: 'first' } })).toBe(false)
  expect(hasDisabledCase({ ...fact, config: { mode: 'safe', host: 'second' } })).toBe(false)
  expect(hasDisabledCase({ ...fact, config: { host: 'first' } })).toBe(false)
  expect(hasDisabledCase({ ...fact, behavior: 'other' })).toBe(false)
  expect(hasDisabledCase({ ...fact, disposition: 'unselected' })).toBe(false)
  expect(hasDisabledCase(obligations[0])).toBe(false)
})
