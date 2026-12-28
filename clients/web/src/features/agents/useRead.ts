import { useEffect, useEffectEvent, useReducer, useRef, useState } from 'react'

interface Read<T> {
  scope: string
  data?: T
  error?: string
  loading: boolean
}

// Ignore stale completions when leaving a Target, thread, or revision. Coalesce
// bursts of stream events into a single follow-up read, even on slow connections.
export function useRead<T>(
  scope: string | undefined,
  read: (signal: AbortSignal) => Promise<T>,
  eventTick = 0,
) {
  const [state, setState] = useState<Read<T>>()
  const [nonce, reload] = useReducer((n) => n + 1, 0)
  const request = useRef<(() => void) | null>(null)
  const fetchData = useEffectEvent(read)

  useEffect(() => {
    if (!scope) return
    const controller = new AbortController()
    const { signal } = controller
    let busy = false
    let pending = false
    request.current = async () => {
      if (busy) {
        pending = true
        return
      }
      busy = true
      setState((old) => ({ ...(old?.scope === scope && old), scope, loading: true }))
      do {
        pending = false
        try {
          const data = await fetchData(signal)
          if (!signal.aborted) setState({ scope, data, loading: pending })
        } catch (cause) {
          if (signal.aborted) return
          const error = cause instanceof Error ? cause.message : 'Unable to load data.'
          setState((old) => ({ ...old, scope, error, loading: pending }))
        }
      } while (pending && !signal.aborted)
      busy = false
    }
    return () => {
      request.current = null
      controller.abort()
    }
  }, [scope])

  useEffect(() => {
    request.current?.()
  }, [scope, eventTick, nonce])

  const current = state?.scope === scope ? state : undefined
  return {
    data: current?.data,
    error: current?.error,
    loading: current?.loading ?? Boolean(scope),
    reload,
  }
}
