import { ApiError, type TargetApi } from '../api'
import type { RunSummary } from '../generated'

export type History = {
  runs: RunSummary[]
  openRuns: RunSummary[]
  hasOlderRuns: boolean
}

export const pageSize = 50

function validate(items: RunSummary[], target: string) {
  if (items.some((item) => item.target_id !== target))
    throw new ApiError('Received a run for a different Target.', 'target_mismatch', 403)
  if (new Set(items.map((item) => item.id)).size !== items.length)
    throw new Error('Received duplicate run summaries.')
  return items
}

function open({ status }: RunSummary) {
  return ['running', 'queued', 'stopping', 'stopped', 'aborting'].includes(status)
}

// The extra summary identifies an exact final page without a trailing empty request.
async function page(api: TargetApi, target: string, before?: string) {
  const items = validate(await api.runs({ limit: pageSize + 1, before }), target)
  return { runs: items.slice(0, pageSize), hasOlderRuns: items.length > pageSize }
}

export async function olderHistory(api: TargetApi, target: string, current: History) {
  const before = current.runs.at(-1)?.id
  if (!current.hasOlderRuns || !before) return current
  const next = await page(api, target, before)
  return {
    runs: validate([...current.runs, ...next.runs], target),
    hasOlderRuns: next.hasOlderRuns,
    openRuns: current.openRuns,
  }
}

async function head(api: TargetApi, target: string, previous?: History) {
  if (!previous?.runs.length) return page(api, target)
  const [latest] = validate(await api.runs({ limit: 1 }), target)
  if (!latest) return { runs: [], hasOlderRuns: false }
  if (latest.id === previous.runs[0].id)
    return { runs: [latest, ...previous.runs.slice(1)], hasOlderRuns: previous.hasOlderRuns }

  const next = await page(api, target)
  // Keep already loaded pages only when the ranges overlap. After a long
  // disconnect a gap must not masquerade as a complete history.
  const overlap = previous.runs.findIndex((item) => item.id === next.runs.at(-1)?.id)
  if (overlap < 0 || !next.hasOlderRuns) return next
  // A tab left open on a busy Target should retain only the pages the user
  // requested. Direct links keep working when a run moves beyond this window.
  const capacity = Math.ceil(previous.runs.length / pageSize) * pageSize
  const merged = [...next.runs, ...previous.runs.slice(overlap + 1)]
  return {
    runs: validate(merged.slice(0, capacity), target),
    hasOlderRuns: previous.hasOlderRuns || merged.length > capacity,
  }
}

export async function recentHistory(
  api: TargetApi,
  target: string,
  previous?: History,
): Promise<History> {
  const current = await head(api, target, previous)
  // A very old paused job can still own resources. Keep the Target's entire
  // open set independently of the chronological slice visible in history.
  if (!current.hasOlderRuns && !previous?.openRuns.length)
    return { ...current, openRuns: current.runs.filter(open) }
  const openRuns = validate(await api.openRuns(), target)
  const active = new Map(openRuns.map((item) => [item.id, item]))
  for (const [index, run] of current.runs.entries()) {
    const updated = active.get(run.id)
    if (updated) {
      if (updated.revision > run.revision) current.runs[index] = updated
    } else if (open(run)) {
      // Only request the final summaries of runs that just left the open set.
      const [closed] = validate([await api.runSummary(run.id)], target)
      if (closed.id !== run.id) throw new Error('Received a different run summary.')
      current.runs[index] = closed
    }
  }
  return { ...current, openRuns }
}
