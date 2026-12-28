import { expect, it } from 'vitest'
import { compareRuns } from './comparison'
import { sample } from './tests/sample'

it('identifies different slice boundaries when comparing a shared obligation', () => {
  const current = sample()
  const prior = sample('prior')
  current.plan.scope.slice = { number: 1, rows: 64 }
  prior.plan.scope.slice = { number: 1, rows: 32 }
  expect(compareRuns(current, prior)[0].differences).toEqual(['Sampling'])
})

it('aligns by logical promise and distinguishes changed verdicts from changed conditions', () => {
  const current = sample()
  const prior = sample('old')
  prior.assessment.cells[0].verdict = 'pass'
  prior.plan.source_revision = 'src-100'
  expect(compareRuns(current, prior)[0].change).toBe('decision')
  expect(compareRuns(current, prior)[0].differences).toEqual(['Source revision'])
  prior.plan.obligations[0].digest = 'superseded'
  prior.plan.definition.cases[0].fixture = 'changed'
  prior.jobs[0].host = 'other'
  prior.plan.assignments[0].min_pass = 2
  const [row] = compareRuns(current, prior)
  expect(row.change).toBe('inputs')
  expect(row.differences).toEqual(
    expect.arrayContaining(['Expectation', 'Case', 'Fixture', 'Host', 'Sampling']),
  )
  expect(row.current?.contributions[0].results).toEqual(current.assessment.checks)
})

it('separates changes in eligibility, additions and removals from test outcomes', () => {
  const prior = sample('old')
  const current = sample()
  current.plan.obligations[0].disposition = 'excluded'
  current.assessment.cells = []
  prior.plan.obligations.push({ ...prior.plan.obligations[0], key: 'gone' })
  current.plan.obligations.push({ ...current.plan.obligations[0], key: 'new' })
  const rows = compareRuns(current, prior)
  expect(rows.find((row) => row.key === 'gone')?.change).toBe('removed')
  expect(rows.find((row) => row.key === 'new')?.change).toBe('added')
  expect(rows.find((row) => row.key === 'obligation')?.change).toBe('scope')
})

it('does not assume a missing assessment is a pass or compare different Targets', () => {
  const current = sample()
  current.assessment.cells = []
  expect(compareRuns(current)[0].current?.state).toBe('unavailable')
  expect(() => compareRuns(current, { ...sample(), target_id: 'different' })).toThrow(/Target/)
})

it('detects changes in provisional grades even when the obligation verdict is stable', () => {
  const prior = sample('prior')
  const current = sample()
  current.assessment.checks[0].provisional = false
  const [row] = compareRuns(current, prior)
  expect(row.change).toBe('grade')
  expect(row.prior?.provisional).toBe(true)
  expect(row.current?.provisional).toBe(false)
})
