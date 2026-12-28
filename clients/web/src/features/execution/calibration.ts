import type { Calibration, CheckResult, JudgeReference, ReferenceInput, Run } from '../../generated'
import { terminal } from './controls'

export const decisions = ['pass', 'fail', 'inconclusive'] as const
export type Decision = (typeof decisions)[number]
export type JudgeCheck = CheckResult & { verdict: Decision; attempt_id: string }

function decision(value: string): value is Decision {
  return decisions.some((item) => item === value)
}

export function eligibleChecks(run: Run): JudgeCheck[] {
  if (!terminal(run.status)) return []
  const judged = new Set(
    run.plan.definition.behaviors
      .filter((item) => item.check.field === 'grade')
      .map((item) => item.key),
  )
  return run.assessment.checks.filter(
    (check): check is JudgeCheck =>
      check.provisional &&
      !!check.attempt_id &&
      decision(check.verdict) &&
      judged.has(check.behavior),
  )
}

// Trials share a planned check key, and only the accepted attempt is eligible.
export function checkId(check: Pick<CheckResult, 'key' | 'trial_id' | 'attempt_id'>) {
  return JSON.stringify([check.key, check.trial_id, check.attempt_id])
}

function matches(run: Run, data: Calibration | JudgeReference) {
  return (
    data.target_id === run.target_id &&
    data.run_id === run.id &&
    data.assessment_digest === run.assessment.digest
  )
}

export function verifyReference(run: Run, check: JudgeCheck, reference: JudgeReference) {
  if (
    !matches(run, reference) ||
    checkId(check) !== checkId(reference) ||
    !decision(reference.verdict)
  ) {
    throw new Error('The human reference does not match this assessment and attempt.')
  }
  return reference
}

export function comparison(run: Run, checks: JudgeCheck[], data: Calibration) {
  if (!matches(run, data)) throw new Error('Calibration does not match this run and assessment.')
  const eligible = new Map(checks.map((check) => [checkId(check), check]))
  const references = new Map<string, JudgeReference>()
  for (const reference of data.references) {
    const id = checkId(reference)
    const check = eligible.get(id)
    if (!check || references.has(id)) throw new Error('Unexpected or duplicate human reference.')
    references.set(id, verifyReference(run, check, reference))
  }
  return { groups: data.groups, references }
}

export function referenceInput(
  run: Run,
  check: JudgeCheck,
  previous: JudgeReference | undefined,
  verdict: Decision,
  reason: string,
): ReferenceInput {
  return {
    assessment_digest: run.assessment.digest,
    key: check.key,
    trial_id: check.trial_id,
    attempt_id: check.attempt_id,
    previous_id: previous ? verifyReference(run, check, previous).id : null,
    verdict,
    reason,
  }
}
