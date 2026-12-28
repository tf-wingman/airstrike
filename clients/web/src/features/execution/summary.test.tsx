// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'
import type { Assessment } from '../../generated'
import { Breakdown, Coverage } from './summary'

afterEach(cleanup)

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
      <Coverage assessment={assessment} />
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
      <Coverage assessment={{ ...assessment, coverage, counts }} />
      <Breakdown counts={counts} />
    </>,
  )
  expect(screen.getAllByText('Unavailable')).toHaveLength(3)
  expect(screen.getByText('No selection')).toBeTruthy()
})
