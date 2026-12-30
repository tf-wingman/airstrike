import { MessageSquare } from 'lucide-react'
import type { ChatView } from '../../generated'
import type { Page } from '../../routes'
import { useChatDock } from '../../shell/chatDock'
import { Button } from '../../ui'
import { useWorkspace } from '../../workspace'

type Focus = Pick<ChatView, 'kind' | 'key' | 'enabled' | 'run_id' | 'job_id'> & { page: Page }

// Carry stable references across drawer dismissal. The Coordinator resolves
// details on the server, without copying form data, logs or Agent instructions.
export function AskInChat({
  focus,
  close,
  disabled,
  small,
  label = 'Ask in chat',
}: {
  focus: Focus
  close?: () => void
  disabled?: boolean
  small?: boolean
  label?: string
}) {
  const { target, revision } = useWorkspace()
  const dock = useChatDock()
  function open() {
    const { page, kind, key, enabled, run_id, job_id } = focus
    dock.pick({
      target_id: target.id,
      revision,
      page,
      kind,
      key,
      enabled,
      run_id,
      job_id,
      config: {},
      column: '',
      dirty: false,
    })
    close?.()
  }
  return (
    <Button small={small} disabled={disabled} icon={MessageSquare} onClick={open}>
      {label}
    </Button>
  )
}
