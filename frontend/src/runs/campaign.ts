import type { Choice } from './Cases'

export const purposes = {
  pr: 'Pull request', merge: 'Merge', broader: 'Broader coverage', release: 'Release',
}

export interface Selection {
  purpose: keyof typeof purposes
  selected: Choice[]
  targets: string[]
}

export interface ScheduleInput {
  name: string
  selection: Selection
  cron: string
  timezone: string
  enabled: boolean
}

export interface Schedule extends ScheduleInput {
  id: string
  updated_at: string
  next_run: string | null
  last_error: string
}

export function schedulePath(base: string, schedule: Schedule) {
  return base + '/schedules/' + encodeURIComponent(schedule.id) +
    '?updated_at=' + encodeURIComponent(schedule.updated_at)
}

export function projectPath(id: string) {
  return '/api/projects/' + encodeURIComponent(id)
}

export function count(value: number, label: string) {
  return value + ' ' + label + (value === 1 ? '' : 's')
}

/** Procedure execution IDs have a reserved namespace. Their suffix may be a hash. */
export function isProcedure(id: string) {
  return id.startsWith('journey.')
}
