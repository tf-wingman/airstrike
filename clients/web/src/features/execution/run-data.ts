import { useEffect, useState } from 'react'
import { ApiError } from '../../connection'
import type { Run } from '../../generated'
import { errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'

type Snapshot = { id: string; target: string; run?: Run; error?: string; inaccessible?: boolean }

// A missing or denied object must disappear even if the last successful
// response remains available during a transient connection interruption.
export function inaccessible(error: unknown) {
  return error instanceof ApiError && [401, 403, 404, 410].includes(error.status)
}

export function useRun(id?: string) {
  const { target, latestRun, runs, openRuns, api, stale } = useWorkspace()
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [retry, setRetry] = useState(0)
  // An open job can predate the oldest loaded summary. The transition out
  // of the open set also triggers a final evidence read for that deep link.
  const revision = (openRuns?.find((item) => item.id === id) ?? runs.find((item) => item.id === id))
    ?.revision
  const current = snapshot?.id === id && snapshot?.target === target.id ? snapshot : undefined
  const latest = latestRun?.id === id && latestRun?.target_id === target.id ? latestRun : undefined
  const loaded = !!latest && latest.revision >= (revision ?? 0)
  const run =
    !loaded && current?.inaccessible
      ? undefined
      : latest && (!current?.run || latest.revision >= current.run.revision)
        ? latest
        : current?.run

  useEffect(() => {
    if (!id || loaded) return
    const controller = new AbortController()
    const { signal } = controller
    async function read(runId: string) {
      try {
        const response = await api.run(runId, signal)
        if (signal.aborted) return
        if (response.id !== runId || response.target_id !== target.id) {
          throw new Error('Run identity did not match this Target.')
        }
        setSnapshot((prior) => {
          if (
            prior?.run?.id === runId &&
            prior.target === target.id &&
            prior.run.revision > response.revision
          )
            return prior
          return { run: response, target: target.id, id: runId }
        })
      } catch (err) {
        if (signal.aborted) return
        const denied = inaccessible(err)
        setSnapshot((prior) => ({
          target: target.id,
          id: runId,
          run: !denied && prior?.id === runId && prior.target === target.id ? prior.run : undefined,
          inaccessible: denied,
          error: errorMessage(err),
        }))
      }
    }
    void read(id)
    return () => controller.abort()
  }, [api, id, target.id, loaded, revision, retry])

  const error = loaded ? undefined : current?.error
  return {
    run,
    error,
    stale: stale || !!error || !!(revision && run && run.revision < revision),
    reload() {
      setRetry((value) => value + 1)
    },
    onUpdate(next: Run) {
      if (next.id !== id || next.target_id !== target.id) return
      setSnapshot((prior) => {
        if (
          prior?.id === id &&
          prior.target === target.id &&
          (prior.inaccessible || (prior.run && prior.run.revision > next.revision))
        )
          return prior
        return { target: target.id, id, run: next }
      })
    },
  }
}
