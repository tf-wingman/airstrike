import { useEffect, useState } from 'react'
import type { Run } from '../../generated'
import { errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'

type Snapshot = { id: string; target: string; run?: Run; error?: string }

export function useRun(id?: string) {
  const { target, latestRun, runs, api, stale } = useWorkspace()
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [retry, setRetry] = useState(0)
  const revision = runs.find((item) => item.id === id)?.revision
  const current = snapshot?.id === id && snapshot?.target === target.id ? snapshot : undefined
  const latest = latestRun?.id === id && latestRun?.target_id === target.id ? latestRun : undefined
  const run =
    latest && (!current?.run || latest.revision >= current.run.revision) ? latest : current?.run
  const loaded = !!latest && latest.revision >= (revision ?? 0)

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
        setSnapshot((prior) => ({
          target: target.id,
          id: runId,
          run: prior?.id === runId && prior.target === target.id ? prior.run : undefined,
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
      if (next.id === id && next.target_id === target.id)
        setSnapshot({ target: target.id, id, run: next })
    },
  }
}
