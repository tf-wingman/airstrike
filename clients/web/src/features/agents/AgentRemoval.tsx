import { useEffect, useRef, useState } from 'react'
import type { Agent } from '../../generated'
import { Button, Dialog, Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { editRestriction } from './Revisions'

export function AgentRemoval({ agent, onClose }: { agent: Agent; onClose: () => void }) {
  const { snapshot, canWrite, revision, stale, navigate, saveDefinition, notice } = useWorkspace()
  const [base] = useState(() => ({ definition: snapshot.definition, revision }))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const remaining = base.definition.agents.filter((item) => item.key !== agent.key)
  const lastCoordinator =
    agent.role === 'coordinator' && !remaining.some((a) => a.role === 'coordinator' && !a.disabled)
  const linked =
    base.definition.cases.some((item) =>
      item.steps.some((s) => s.task.kind === 'agent' && s.task.agent === agent.key),
    ) ||
    base.definition.behaviors.some(
      (b) =>
        b.check.field === 'grade' &&
        b.check.judge === agent.key &&
        ['allow', 'refuse'].includes(b.expectation),
    )
  const reason =
    editRestriction(canWrite, stale) ??
    (base.revision !== revision
      ? 'The Target changed. Review this Agent again.'
      : linked
        ? 'Reassign linked assertions or test steps before removing this Agent.'
        : undefined)

  async function remove() {
    if (busy || reason) return
    setBusy(true)
    setError('')
    try {
      await saveDefinition(
        { ...base.definition, agents: remaining },
        'Remove Agent · ' + agent.key,
        base.revision,
      )
      if (mounted.current) {
        notice('Removed Agent ' + agent.key + '.')
        navigate('agents')
        onClose()
      }
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      title={'Remove ' + agent.name + '?'}
      description={'Agent ' + agent.key + ' · Target revision ' + base.revision}
      onClose={onClose}
      busy={busy}
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger" disabled={!!reason} busy={busy} onClick={remove}>
            Confirm removal
          </Button>
        </>
      }
    >
      <div className="stack">
        <p>
          Remove this Agent from future work. Earlier messages remain in Target history. Reusing
          this key can resume the same provider thread.
        </p>
        <p className="muted">
          To keep the thread visible while suspending new work, disable the Agent in its settings.
        </p>
        {lastCoordinator && (
          <Notice tone="warning">
            No enabled Coordinator will remain. Add or enable another to restore coordination and
            chat approvals.
          </Notice>
        )}
        {reason && <Notice tone="warning">{reason}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
      </div>
    </Dialog>
  )
}
