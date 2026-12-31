export type Outcome = 'passed' | 'failed' | 'blocked' | 'skipped' | 'incomplete' | 'unverified'

export interface Observation {
  case_id: string
  variant_id: string
  revision: number
  target: string
  attempt: number
  check_id: string
  action: string
  actual: unknown
  evidence: string
  judgment: boolean | null
}

export interface CheckResult {
  step_id: string
  check_id: string
  required: boolean
  cleanup: boolean
  expected?: unknown
  actual?: unknown
  event_lines?: number[]
  comparison: string
  outcome: Outcome
  reason: string
  manual_by: string
  manual: (Observation & { observer: string; time: string }) | null
}

export interface Attempt {
  attempt: number
  native_attempt: number
  started: boolean
  outcome: Outcome
  native_outcome: Outcome | null
  reason: string
  cleanup: Outcome | null
  checks: CheckResult[]
  evidence: string[]
  trials: number
  duration_ms: number | null
}

export interface VariantResult {
  case_id: string
  revision: number
  variant_id: string
  target: string
  profile_id: string
  native_id: string
  outcome: Outcome
  reason: string
  attempts: Attempt[]
}
