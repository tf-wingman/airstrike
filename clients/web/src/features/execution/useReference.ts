import { useEffect, useRef, useState } from 'react'
import { ApiError } from '../../connection'
import type { JudgeReference, Run } from '../../generated'
import { errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { referenceInput, verifyReference, type JudgeCheck, type Decision } from './calibration'
import { inaccessible } from './run-data'

export type Refresh = { stale: boolean; loading: boolean; reload: () => void }
export type Review = {
  run: Run
  check: JudgeCheck
  current?: JudgeReference
  close: () => void
  refresh: Refresh
}

export function useReference({ run, check, current, close, refresh }: Review) {
  const { api, me, target, canWrite, notice } = useWorkspace()
  const writable = !target.archived && (target.access === 'owner' || target.access === 'operator')
  // A live update must never silently retarget an open correction.
  const [base, setBase] = useState(current)
  const [verdict, setVerdict] = useState<Decision | ''>('')
  const [reason, setReason] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])
  const changed = base?.id !== current?.id
  const bytes = new TextEncoder().encode(reason).byteLength
  const invalid =
    bytes > 1024
      ? 'Use at most 1,024 UTF-8 bytes.'
      : reason.includes('\0')
        ? 'Remove null characters.'
        : reason && !reason.trim()
          ? 'Enter a reason.'
          : ''
  const ready =
    writable &&
    canWrite &&
    !busy &&
    !changed &&
    !refresh.stale &&
    !refresh.loading &&
    !!verdict &&
    !!reason &&
    !invalid
  function acceptLatest() {
    setBase(current)
    setError('')
  }
  async function save() {
    if (!ready || !verdict || request.current) return
    const controller = new AbortController()
    request.current = controller
    setBusy(true)
    setError('')
    try {
      const input = referenceInput(run, check, base, verdict, reason)
      const result = await api.recordReference(run.id, input, controller.signal)
      if (controller.signal.aborted) return
      const receipt = verifyReference(run, check, result)
      if (
        receipt.reviewer_id !== me.id ||
        receipt.verdict !== verdict ||
        receipt.previous_id !== input.previous_id
      )
        throw new Error('The receipt differs from the submitted reference.')
      notice('Human reference recorded. The run verdict is unchanged.', 'success')
      refresh.reload()
      close()
    } catch (cause) {
      if (controller.signal.aborted) return
      setError(errorMessage(cause))
      if (
        !(cause instanceof ApiError) ||
        inaccessible(cause) ||
        cause.status === 409 ||
        cause.code === 'uncertain'
      )
        refresh.reload()
    } finally {
      request.current = null
      if (!controller.signal.aborted) setBusy(false)
    }
  }
  return {
    writable,
    verdict,
    setVerdict,
    reason,
    setReason,
    busy,
    error,
    changed,
    bytes,
    invalid,
    ready,
    acceptLatest,
    save,
  }
}
