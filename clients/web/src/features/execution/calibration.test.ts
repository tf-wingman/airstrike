import { expect, it } from 'vitest'
import { checkId, comparison, eligibleChecks, referenceInput, verifyReference } from './calibration'
import { calibration, judged, reference } from './tests/judge'
import { sample } from './tests/run'

it('limits calibration to recorded provisional Judge decisions on terminal runs', () => {
  const run = judged()
  const check = run.assessment.checks[0]
  run.assessment.checks.push(
    { ...check, verdict: 'blocked' },
    { ...check, trial_id: 'second', verdict: 'inconclusive' },
    { ...check, attempt_id: null },
    { ...check, provisional: false },
  )
  expect(eligibleChecks(run).map((item) => item.trial_id)).toEqual(['trial', 'second'])
  expect(eligibleChecks({ ...run, status: 'stopped' })).toEqual([])
  expect(eligibleChecks(sample())).toEqual([])
})

it('pins the selected attempt and prior reference even when trials share one check key', () => {
  const run = judged()
  const current = reference(run)
  const check = eligibleChecks(run)[0]
  const other = { ...check, trial_id: 'another', attempt_id: 'second' }
  const review = comparison(run, [check, other], calibration(run, [current]))
  expect(review.references.get(checkId(check))).toBe(current)
  expect(review.references.get(checkId(other))).toBeUndefined()
  expect(referenceInput(run, check, current, 'fail', 'No receipt')).toEqual({
    assessment_digest: 'assessment-digest',
    key: 'check',
    trial_id: 'trial',
    attempt_id: 'attempt',
    previous_id: current.id,
    verdict: 'fail',
    reason: 'No receipt',
  })
  expect(() => referenceInput(run, other, current, 'pass', 'ok')).toThrow('attempt')
})

it('rejects duplicate references and mismatched snapshots, histories and receipts', () => {
  const run = judged()
  const checks = eligibleChecks(run)
  const ref = reference(run)
  for (const field of ['target_id', 'run_id', 'assessment_digest']) {
    const data = { ...calibration(run), [field]: 'other' }
    expect(() => comparison(run, checks, data)).toThrow('assessment')
  }
  for (const field of [
    'target_id',
    'run_id',
    'assessment_digest',
    'key',
    'trial_id',
    'attempt_id',
    'verdict',
  ]) {
    expect(() => verifyReference(run, checks[0], { ...ref, [field]: 'other' })).toThrow('attempt')
  }
  expect(() => comparison(run, checks, calibration(run, [ref, ref]))).toThrow('duplicate')
})
