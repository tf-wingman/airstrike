import { count, type Selection } from './campaign'
import type { Outcome, VariantResult } from './results'

export type Counts = Record<Outcome | 'cases' | 'variants' | 'trials' | 'attempts' | 'discovered' | 'collected'
  | 'selected' | 'started' | 'checked' | 'completed' | 'required_gaps', number> & { required_obligations?: number }

export function requiredGaps({ required_gaps: gaps, required_obligations: total }: Counts) {
  if (total === 0) return 'No required obligations recorded'
  if (total === undefined) return count(gaps, 'required gap')
  return `Required evidence gaps · ${gaps} of ${total}`
}

interface Progress {
  total: number
  completed: number
  blocked: number
  active: string[]
  cleanup: string[]
  event: { source: string; time: string; sequence: number; event: string; case_id: string; variant_id: string; evidence: string }
}

export interface Run {
  id: string
  generation: number
  parser_revision: string
  created_at: string
  status: 'queued' | 'running' | 'paused' | 'stopping' | 'stopped' | 'completed' | 'interrupted' | 'failed'
  trigger: string
  source_revision: string
  test_revision: string
  selection: Selection
  journey_sources: Record<string, string>
  case_titles?: Record<string, string>
  targets: { id: string; build: string }[]
  progress: Progress | null
  result?: {
    state: string
    results: VariantResult[]
    issues: string[]
    unknown: string[]
    elapsed_ms: number
    runner_ms: number
  } | null
  error: string
  files: string[]
  unavailable: string[]
  counts: Counts | null
}

export function active(run: Run) {
  return ['queued', 'running', 'paused', 'stopping'].includes(run.status)
}

export function duration(ms: number) {
  if (ms < 1000) return ms + ' ms'
  const hours = Math.floor(ms / 3_600_000)
  const minutes = Math.floor(ms / 60_000) % 60
  const seconds = (ms % 60_000) / 1000
  return [hours && hours + ' h', (minutes || hours) && minutes + ' min', seconds + ' s']
    .filter(Boolean).join(' ')
}

/** Recovery may finish with uncertain work that must stay interrupted. */
export function needsRecovery(run: Run) {
  return run.status === 'failed' ||
    (run.status === 'interrupted' && (run.result?.state !== 'interrupted' || !!run.error))
}

export function fileUrl(path: string, file: string) {
  return path + '/file?path=' + encodeURIComponent(file)
}
