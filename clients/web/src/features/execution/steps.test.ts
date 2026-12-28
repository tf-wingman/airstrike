import { expect, it } from 'vitest'
import type { Step } from '../../generated'
import { sample } from './tests/run'
import { activeSteps } from './steps'

it('follows selected prerequisites and skips unrelated agent and scripted actions', () => {
  const { plan } = sample()
  const test = plan.definition.cases[0]
  const step = test.steps[0]
  const agent: Step = {
    ...step,
    key: 'chat',
    behaviors: [],
    task: {
      kind: 'agent',
      agent: 'driver',
      goal: 'Explore',
      rationale: 'Adaptive task',
    },
  }
  test.steps = [
    { ...step, key: 'prepare', behaviors: [] },
    { ...agent, key: 'unused' },
    agent,
    { ...step, key: 'fixture', behaviors: ['another'], requires: ['chat'] },
    { ...step, requires: ['fixture'] },
    { ...step, key: 'out-of-scope', behaviors: ['other'] },
    { ...step, key: 'cleanup', behaviors: [] },
  ]
  expect(activeSteps(test, plan.assignments[0]).map((s) => s.key)).toEqual([
    'prepare',
    'chat',
    'fixture',
    'invoke',
    'cleanup',
  ])
  expect(activeSteps(test, { ...plan.assignments[0], checks: [] })).toEqual(test.steps)
  expect(activeSteps(test)).toEqual(test.steps)
})
