import type { Calibration, JudgeReference, Run } from '../../../generated'
import { sample } from './run'

export function judged(id = 'judged') {
  const run = sample(id)
  run.plan.definition.agents.push({
    key: 'reviewer',
    name: 'Response judge',
    role: 'judge',
    provider: 'codex',
    model: 'test-model',
    effort: 'high',
    instructions: '',
    disabled: false,
  })
  const matcher = run.plan.definition.behaviors[0].check
  matcher.field = 'grade'
  matcher.judge = 'reviewer'
  matcher.rubric =
    'The reply must acknowledge the request. Pass if it confirms receipt in plain language. Fail if it only restates the processing time. Abstain when the reply is ambiguous.'
  const check = run.assessment.checks[0]
  check.reason = 'No acknowledgement.'
  check.expected = 'Judge reviewer • ' + matcher.rubric
  check.actual = 'fail'
  const observation = run.jobs[0].trials[0].attempts[0].observations[0]
  observation.stdout = 'Requests usually take one business day to process.'
  observation.data = null
  observation.grades.push({
    behavior: 'ack',
    agent: 'reviewer',
    model: 'test-model',
    effort: 'high',
    verdict: 'fail',
    reason: check.reason,
    provisional: true,
    citations: ['/stdout'],
  })
  return run
}

export function reference(run: Run): JudgeReference {
  const check = run.assessment.checks[0]
  return {
    id: 'reference-one',
    target_id: run.target_id,
    run_id: run.id,
    reviewer_id: 'tester',
    key: check.key,
    trial_id: check.trial_id,
    attempt_id: check.attempt_id!,
    assessment_digest: run.assessment.digest,
    previous_id: null,
    created_at: run.created_at,
    reason: 'The reply confirms receipt.',
    verdict: 'pass',
  }
}

export function calibration(run: Run, references: JudgeReference[] = []): Calibration {
  return {
    target_id: run.target_id,
    run_id: run.id,
    assessment_digest: run.assessment.digest,
    references,
    groups: [
      {
        behavior: 'ack',
        judge: 'reviewer',
        provider: 'codex',
        model: 'test-model',
        effort: 'high',
        rubric_digest: 'test-rubric',
        eligible: 1,
        unavailable: 0,
        abstentions: 0,
        reviewed: references.length,
        reference_pass: Number(references[0]?.verdict === 'pass'),
        reference_fail: Number(references[0]?.verdict === 'fail'),
        reference_inconclusive: Number(references[0]?.verdict === 'inconclusive'),
        agreements: Number(references[0]?.verdict === 'fail'),
        false_accepts: 0,
        false_rejects: Number(references[0]?.verdict === 'pass'),
        reviewed_abstentions: 0,
      },
    ],
  }
}
