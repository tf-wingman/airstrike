import { useEffect, useMemo, useState } from 'react'
import { Crosshair, MousePointerClick, Pin, X } from 'lucide-react'
import type { ChatView } from '../../generated'
import type { TargetRoute } from '../../routes'
import { useChatDock } from '../../shell/chatDock'
import { Button, IconButton } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useMatrixDrafts } from '../matrix/drafts'
import { readLink } from '../matrix/links'
import { describeView, pageView } from './chatView'

// A pin can survive closing its Inspector, never opening a different record.
function matches(pin: ChatView, page: ChatView, route: TargetRoute) {
  if (pin.target_id !== page.target_id || pin.revision !== page.revision || pin.page !== page.page)
    return false
  if (pin.page === 'results') return pin.run_id === page.run_id || pin.run_id === route.sub
  if (pin.page === 'matrix') {
    if (pin.run_id !== page.run_id) return false
    // A frozen matrix from an older run is loaded by the grid, not by the shell.
    if (page.kind === 'run') return pin.key === (readLink(route.sub)?.matrix ?? pin.key)
    if (page.key !== pin.key) return false
    if (page.kind === 'matrix') return true
    return (
      page.kind === 'cell' &&
      pin.column === page.column &&
      Object.keys(pin.config).length === Object.keys(page.config).length &&
      Object.entries(pin.config).every(([key, value]) => page.config[key] === value)
    )
  }
  if (pin.page === 'cases' && page.kind === 'run')
    return pin.run_id === page.run_id && pin.key === route.id
  if (pin.kind === 'revision' && page.kind === 'settings') return page.key === 'revisions'
  if (!page.kind && !route.id) return true
  return (
    pin.kind === page.kind &&
    pin.key === page.key &&
    (!page.run_id || page.run_id === pin.run_id) &&
    (!page.job_id || page.job_id === pin.job_id)
  )
}

export function useChatFocus() {
  const { route, snapshot, latestRun, catalog, target } = useWorkspace()
  const { selected, clear } = useChatDock()
  const drafts = useMatrixDrafts(target.id)
  const pending = route.page === 'matrix' && !route.id && !route.sub ? drafts.latest : undefined
  const [hidden, setHidden] = useState(false)
  const page = useMemo(() => {
    const visible = pending
      ? { ...route, sub: JSON.stringify({ matrix: pending.base.key }) }
      : route
    return pageView(visible, snapshot, latestRun, catalog)
  }, [route, snapshot, latestRun, catalog, pending])
  const pinned = selected && matches(selected, page, route) ? selected : undefined
  useEffect(() => {
    if (selected && !pinned) clear()
  }, [selected, pinned, clear])
  useEffect(() => setHidden(false), [route.page, route.id, route.sub, selected])
  const active = pinned ?? (hidden ? undefined : page)
  // A pick records saved values. The user can still start or discard a
  // local draft after picking, without changing the saved revision.
  const dirty =
    active?.page === 'matrix' && !active.run_id ? !!drafts.get(active.key) : active?.dirty
  const view = active && active.dirty !== dirty ? { ...active, dirty: !!dirty } : active
  return {
    view,
    pinned: pinned ? view : undefined,
    remove: pinned ? clear : () => setHidden(true),
    restore: () => setHidden(false),
  }
}

export function ChatFocus({ focus }: { focus: ReturnType<typeof useChatFocus> }) {
  const { snapshot, latestRun } = useWorkspace()
  const dock = useChatDock()
  const { view, pinned } = focus
  if (!view)
    return (
      <Button small variant="quiet" icon={Crosshair} onClick={focus.restore}>
        Include current view
      </Button>
    )
  const frozen = view.run_id && view.run_id === latestRun?.id
  const { title, detail } = describeView(
    view,
    frozen ? latestRun.plan.definition : snapshot.definition,
  )
  const picker = view.page === 'matrix' && ['matrix', 'cell', 'row'].includes(view.kind)
  const state =
    view.kind === 'cell'
      ? view.from
        ? { required: 'Ticked', off: 'Off', not_applicable: 'N/A' }[view.from]
        : 'Undecided'
      : view.enabled === undefined
        ? ''
        : view.enabled
          ? 'On'
          : 'Off'
  const Icon = pinned ? Pin : Crosshair
  return (
    <div
      className="chat-focus"
      data-pinned={!!pinned || undefined}
      role="group"
      aria-label="Chat context"
    >
      <Icon size={14} aria-hidden />
      <div>
        <strong>{title}</strong>
        {state && <span> · {state}</span>}
        <div className="chat-focus-detail">
          {detail}
          {view.dirty && ' · Saved values only'}
        </div>
      </div>
      {picker && (
        <Button
          small
          variant="quiet"
          className="chat-pick"
          icon={MousePointerClick}
          aria-pressed={dock.picking}
          onClick={dock.picking ? dock.cancelPicking : dock.startPicking}
          title="Select a cell or row in the matrix"
        >
          {dock.picking ? 'Cancel' : pinned ? 'Repick' : 'Pick'}
        </Button>
      )}
      <IconButton
        small
        icon={X}
        label={pinned ? 'Remove selection' : 'Exclude current view'}
        onClick={() => {
          dock.cancelPicking()
          focus.remove()
        }}
      />
    </div>
  )
}
