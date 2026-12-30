// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'
import { sample } from '../execution/tests/sample'
import { PlanPreview, indexPlan } from './plan'

afterEach(cleanup)

it('counts distinct planned rows and separates filtered rows from omissions', () => {
  const plan = sample().plan
  plan.scope.matrix = 'requests'
  plan.scope.when = { os: ['test'] }
  plan.definition.matrices = [
    {
      key: 'requests',
      name: 'Request lifecycle',
      description: '',
      values: {},
      dimensions: ['os'],
      columns: ['action:send'],
      variants: ['test', 'other'].map((os) => ({
        config: { os },
        cells: { 'action:send': 'required' },
      })),
    },
  ]
  plan.assignments.push({ ...plan.assignments[0], key: 'another-job' })
  const missing = {
    ...plan.obligations[0],
    key: 'missing',
    disposition: 'missing' as const,
    checks: [],
  }
  plan.obligations.push(missing, {
    ...missing,
    key: 'other',
    disposition: 'unselected',
    config: { os: 'other' },
  })
  render(<PlanPreview plan={plan} />)
  expect(screen.getByText(/1 planned row/)).toBeTruthy()
  expect(screen.getByText('Jobs').previousElementSibling?.textContent).toBe('2')
  expect(screen.getByText('Omitted').previousElementSibling?.textContent).toBe('1')
  expect(screen.getByText('No matching case (1 combination)')).toBeTruthy()
  expect(
    screen.getByText('Outside row filters (1 combination)').closest('details')?.textContent,
  ).toContain('os = other')
})

it('previews just the operator command selected by the assignment dimensions', () => {
  const plan = sample().plan
  plan.assignments[0].config = { mode: 'safe' }
  plan.definition.cases[0].steps[0].task = {
    kind: 'command_map',
    routes: [
      { command: 'write-fast', when: { mode: ['fast'] } },
      { command: 'write-safe', when: { mode: ['safe'] } },
    ],
  }
  render(<PlanPreview plan={plan} />)
  expect(screen.getByText(/Command binding · write-safe/)).toBeTruthy()
  expect(screen.queryByText(/write-fast/)).toBeNull()
})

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

it('separates disabled coverage from missing implementations and other omissions', () => {
  const plan = sample().plan
  plan.assignments = []
  plan.definition.cases[0].disabled = true
  plan.definition.cases[0].when = { os: ['linux'] }
  const missing = { ...plan.obligations[0], disposition: 'missing' as const, checks: [] }
  plan.obligations = [
    { ...missing, key: 'disabled', config: { os: 'linux' } },
    { ...missing, key: 'missing', config: { os: 'macos' } },
    { ...missing, key: 'other', config: { os: 'windows' }, disposition: 'unselected' },
  ]
  render(<PlanPreview plan={plan} />)
  expect(screen.getByText('Omitted').previousElementSibling?.textContent).toBe('3')
  expect(
    screen.getByText('No matching case (1 combination)').closest('details')?.textContent,
  ).toContain('os = macos')
  expect(
    screen.getByText('Matching case disabled (1 combination)').closest('details')?.textContent,
  ).toContain('os = linux')
  expect(
    screen.getByText('Other omissions (1 combination)').closest('details')?.textContent,
  ).toContain('os = windows')
  expect(screen.getByText(/No jobs match this scope/)).toBeTruthy()
  expect(plan.obligations.map(({ disposition }) => disposition)).toEqual([
    'missing',
    'missing',
    'unselected',
  ])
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
