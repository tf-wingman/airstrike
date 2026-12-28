// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'
import { sample } from '../execution/tests/sample'
import { PlanPreview, indexPlan } from './plan'

afterEach(cleanup)

it('surfaces Agent calls, trial requirements and prerequisites before launch', () => {
  const plan = sample().plan
  plan.definition.cases[0].steps[0].task = {
    kind: 'agent',
    agent: 'driver',
    goal: 'Inspect',
    rationale: 'Check legibility',
  }
  plan.definition.behaviors[0].check.judge = 'reviewer'
  plan.assignments[0].requires = ['build-first']
  expect([...indexPlan(plan).roles]).toEqual(['driver', 'reviewer'])
  render(<PlanPreview plan={plan} />)
  expect(screen.getByText(/driver, reviewer/)).toBeTruthy()
  expect(screen.getByText('1 of 1 must pass')).toBeTruthy()
  expect(screen.getByText('build-first')).toBeTruthy()
})

it('shows blocked jobs and omitted combinations as different outcomes', () => {
  const plan = sample().plan
  plan.assignments[0].blocked = 'Missing test Host'
  plan.obligations.push({
    ...plan.obligations[0],
    key: 'omitted',
    disposition: 'excluded',
    reason: 'Unsupported platform',
  })
  render(<PlanPreview plan={plan} />)
  expect(screen.getByText(/All jobs are blocked/)).toBeTruthy()
  expect(screen.getByText('Missing test Host')).toBeTruthy()
  expect(screen.getByText(/Unsupported platform/)).toBeTruthy()
})

it('omits Agent work outside the reviewed selection', () => {
  const plan = sample().plan
  const test = plan.definition.cases[0]
  test.steps.push({
    ...test.steps[0],
    key: 'alternate',
    behaviors: ['unselected'],
    task: {
      kind: 'agent',
      agent: 'optional-driver',
      goal: 'Inspect',
      rationale: 'Evaluate quality',
    },
  })
  expect(indexPlan(plan).roles.size).toBe(0)
  render(<PlanPreview plan={plan} />)
  expect(screen.queryByText(/optional-driver/)).toBeNull()
})
