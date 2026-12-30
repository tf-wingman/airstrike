// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'
import type { Assessment } from '../../generated'
import { Breakdown, Coverage, scopeLabel } from './summary'
import { sample } from './tests/sample'

afterEach(cleanup)

it('distinguishes matrix runs and their selected rows from the whole Target', () => {
  const scope = { ...sample().plan.scope, campaign: '', matrix: 'permissions' }
  expect(scopeLabel(scope)).toBe('Matrix permissions')
  expect(scopeLabel({ ...scope, host: 'lab', when: { host: ['lab'], mode: ['safe'] } })).toBe(
    'Matrix permissions · Host lab · mode=safe',
  )
  expect(
    scopeLabel({ ...scope, when: { os: ['a', 'b'], mode: ['safe'], disk: ['c'], env: ['d'] } }),
  ).toBe('Matrix permissions · os × 2 · mode=safe · disk=c · +1 more')
  expect(scopeLabel({ ...scope, matrix: undefined })).toBe('Target')
})

it('identifies a partial final slice and keeps its row count separate from jobs', () => {
  const run = sample()
  run.plan.scope.host = 'lab'
  run.plan.scope.slice = { number: 3, rows: 64 }
  run.plan.configuration_range = { first: 129, last: 130, total: 130, slices: 3 }
  expect(scopeLabel(run.plan.scope)).toBe('Campaign smoke · Host lab · Slice 3 (size 64)')
  render(<Coverage run={run} />)
  expect(screen.getByText(/Slice 3 of 3 · Configuration rows 129–130 of 130/)).toBeTruthy()
  expect(screen.getByText('1 / 1 planned jobs')).toBeTruthy()
})

const assessment: Assessment = {
  verdict: 'blocked',
  digest: 'digest',
  evaluator: 'test',
  cells: [],
  checks: [],
  counts: { pass: 41, fail: 0, error: 1, blocked: 115, inconclusive: 0, not_run: 0, running: 0 },
  coverage: {
    applicable: 157,
    selected: 157,
    evaluated: 41,
    gaps: 0,
    excluded: 0,
    unselected: 0,
    not_applicable: 5,
    invalid: 0,
    missing: 0,
    truncated: false,
  },
}

it('keeps agreement separate from evaluated coverage and accounts for blocked work', () => {
  render(
    <>
      <Coverage run={{ ...sample(), assessment }} />
      <Breakdown counts={assessment.counts} />
    </>,
  )
  expect(screen.getByText('26.1%')).toBeTruthy()
  expect(screen.getByText('41 / 157 selected obligations')).toBeTruthy()
  expect(screen.getByText('41 / 41 evaluated obligations')).toBeTruthy()
  expect(screen.getByText('115 blocked')).toBeTruthy()
})

it('does not turn an unknown or empty denominator into a passing percentage', () => {
  const coverage = { ...assessment.coverage, selected: 0, evaluated: 0, truncated: true }
  const counts = { ...assessment.counts, pass: 0, error: 0, blocked: 0 }
  render(
    <>
      <Coverage run={{ ...sample(), assessment: { ...assessment, coverage, counts } }} />
      <Breakdown counts={counts} />
    </>,
  )
  expect(screen.getAllByText('Unavailable')).toHaveLength(3)
  expect(screen.getByText('No selection')).toBeTruthy()
})

it('counts usable trials once and includes terminal blocks in job accounting', () => {
  const run = sample()
  run.plan.assignments[0].trials = 2
  run.jobs[0].status = 'blocked'
  const check = run.assessment.checks[0]
  run.assessment.checks.push(
    { ...check, verdict: 'inconclusive' },
    { ...check, trial_id: 'other', verdict: 'error' },
  )
  render(<Coverage run={run} />)
  expect(screen.getByText('1 / 2 planned trials')).toBeTruthy()
  expect(screen.getByText('1 / 1 planned jobs')).toBeTruthy()
})
