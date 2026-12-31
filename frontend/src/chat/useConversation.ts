import { useCallback, useEffect, useRef, useState } from 'react'
import { api, ApiError, message } from '../api'
import { requestId } from '../requestId'
import type { ChatProps, Context, Section } from '../types'

interface Request {
  id: string
  message: string
  page: Section
  context: Context
  image_data_url?: string
}

export interface Turn extends Omit<Request, 'image_data_url'> {
  created_at: string
  status: 'pending' | 'answered' | 'proposed' | 'confirmation' | 'applied' | 'conflict' | 'failed' | 'cancelled'
  reply: string
  path: string
  revision: string
  changes: {field: string; before: unknown; after: unknown}[]
}

export type Action = 'apply' | 'confirm' | 'cancel'
interface Control {id: string; action: Action; revision: string}
type Command = Request | Control

export function useConversation(
  {product, page, context, open, refresh}: ChatProps,
  sent: () => void,
) {
  const path = '/api/projects/' + encodeURIComponent(product.id) + '/chat'
  const [turns, setTurns] = useState<Turn[]>()
  const [error, setError] = useState('')
  const [uncertain, setUncertain] = useState<Command>()
  const [busy, setBusy] = useState(false)
  const locked = useRef(false)
  const automatic = useRef<string | undefined>(undefined)
  const dirty = !!context.dirty
  const pending = turns?.find(t => t.status === 'pending')

  // Loading a conversation must never apply an old proposal. Only a command
  // sent from this panel can authorize a direct, reversible draft edit.
  useEffect(() => {
    if (dirty) automatic.current = undefined
  }, [dirty])

  const receive = useCallback((turn: Turn) => {
    setTurns(history => {
      if (!history || !history.some(t => t.id === turn.id)) return [...(history ?? []), turn]
      return history.map(t => t.id === turn.id ? turn : t)
    })
    if (turn.status === 'applied') refresh()
  }, [refresh])

  useEffect(() => {
    if (!open || turns || error) return
    const controller = new AbortController()
    const signal = controller.signal
    api.get<Turn[]>(path, signal).then(history => {
      if (!signal.aborted) setTurns(history)
    }).catch(reason => {
      if (!signal.aborted) setError('Cannot load the conversation. ' + message(reason))
    })
    return () => controller.abort()
  }, [path, open, turns, error])

  // Continue pending work while collapsed. Abort stale reads when the user
  // cancels, so a late poll cannot revive a cancelled assignment.
  useEffect(() => {
    if (!pending || busy || error) return
    const controller = new AbortController()
    const signal = controller.signal
    const timer = setTimeout(async () => {
      try {
        const turn = await api.get<Turn>(path + '/' + pending.id, signal)
        if (turn.id !== pending.id) throw new Error('The reply has a different request ID.')
        if (!signal.aborted && !locked.current) receive(turn)
      } catch (reason) {
        if (!signal.aborted) setError('Cannot read the reply. ' + message(reason))
      }
    }, 1000)
    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [path, pending, busy, error, receive])

  const submit = useCallback(async (command: Command, reconcile = false) => {
    if (locked.current) return
    if (!reconcile && 'action' in command && command.action !== 'cancel' && dirty) return
    locked.current = true
    setBusy(true)
    setError('')
    const requestPath = path + '/' + command.id
    try {
      let turn: Turn
      if (reconcile) {
        // A disconnect leaves the outcome unknown. Read it by the original
        // request ID before offering any further action.
        turn = await api.get<Turn>(requestPath)
      } else if ('action' in command) {
        const {action, revision} = command
        turn = await api.post<Turn>(requestPath + '/control', {action, revision, dirty})
      } else {
        turn = await api.post<Turn>(path, command)
      }
      if (turn.id !== command.id) throw new Error('The reply has a different request ID.')
      setUncertain(undefined)
      receive(turn)
      if ('message' in command) sent()
    } catch (reason) {
      automatic.current = undefined
      if (reason instanceof ApiError && reason.status >= 400 && reason.status < 500) {
        setUncertain(undefined)
        setError(('action' in command ? 'Change not saved. ' : 'Message not sent. ') + message(reason))
      } else {
        setUncertain(command)
        setError('Request status unknown. ' + message(reason))
      }
    } finally {
      locked.current = false
      setBusy(false)
    }
  }, [path, dirty, receive, sent])

  useEffect(() => {
    if (busy || dirty || error || !automatic.current) return
    const proposal = turns?.find(t => t.id === automatic.current && t.status === 'proposed')
    if (!proposal || proposal.context.dirty) return
    automatic.current = undefined
    void submit({id: proposal.id, action: 'apply', revision: proposal.revision})
  }, [turns, busy, dirty, error, submit])

  function send(text: string, image?: string) {
    if (!turns || !text.trim() || pending || locked.current || uncertain) return
    const id = requestId()
    automatic.current = dirty ? undefined : id
    void submit({id, message: text.trim(), page, context: structuredClone(context), image_data_url: image})
  }

  function control(turn: Turn, action: Action) {
    if (locked.current || uncertain || (action !== 'cancel' && turn.context.dirty)) return
    if (automatic.current === turn.id) automatic.current = undefined
    void submit({id: turn.id, revision: turn.revision, action})
  }

  function retry() {
    if (uncertain) void submit(uncertain, true)
    else setError('')
  }

  return {turns, send, control, pending, busy, uncertain, error, retry}
}
