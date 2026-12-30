import { createContext, useCallback, useContext, useEffect, useState } from 'react'
import type { ChatView } from '../generated'
import type { Page } from '../routes'

type Request = { agent?: string; seed?: string; focus: number }
type Dock = {
  open: boolean
  request: Request
  show: (agent?: string, seed?: string, reference?: string) => void
  resume: () => void
  close: () => void
  reference: string
  selected?: ChatView
  pick: (view: ChatView) => void
  clear: () => void
  picking: boolean
  startPicking: () => void
  cancelPicking: () => void
}

const noop = () => {}
export const ChatDockContext = createContext<Dock>({
  open: false,
  request: { focus: 0 },
  show: noop,
  resume: noop,
  close: noop,
  reference: '',
  pick: noop,
  clear: noop,
  picking: false,
  startPicking: noop,
  cancelPicking: noop,
})

export function useChatDock() {
  return useContext(ChatDockContext)
}

const preference = 'airstrike.chat.open'
function restored() {
  try {
    return sessionStorage.getItem(preference) === 'true'
  } catch {
    return false
  }
}

// Only the visibility preference survives a Target switch. No conversation,
// selection, form contents or permission data go into browser storage.
export function useDockState(targetId: string, page: Page | 'targets'): Dock {
  const [open, setOpen] = useState(restored)
  const [request, setRequest] = useState<Request>({ focus: 0 })
  const [selection, setSelection] = useState<ChatView>()
  const [reference, setReference] = useState('')
  const [picking, setPicking] = useState(false)
  useEffect(() => {
    try {
      sessionStorage.setItem(preference, String(open))
    } catch {
      // The in-memory panel still works in storage-restricted browsers.
    }
  }, [open])
  useEffect(() => {
    setPicking(false)
    setSelection(undefined)
    setReference('')
  }, [page, targetId])
  useEffect(() => {
    if (!picking) return
    function escape(event: KeyboardEvent) {
      if (event.key === 'Escape' && !event.isComposing) setPicking(false)
    }
    window.addEventListener('keydown', escape)
    return () => window.removeEventListener('keydown', escape)
  }, [picking])
  const show = useCallback((agent?: string, seed?: string, context?: string) => {
    if (context !== undefined || seed) {
      setSelection(undefined)
      setReference(context ?? '')
    }
    setRequest((previous) => ({ agent, seed, focus: previous.focus + 1 }))
    setOpen(true)
    setPicking(false)
  }, [])
  return {
    open,
    request,
    show,
    resume: () => setOpen(true),
    close: () => {
      setOpen(false)
      setPicking(false)
    },
    reference,
    selected: selection?.target_id === targetId && selection.page === page ? selection : undefined,
    pick: (view) => {
      if (view.target_id !== targetId || view.page !== page) return
      setSelection(view)
      setReference('')
      show()
    },
    clear: () => {
      setSelection(undefined)
      setReference('')
    },
    picking: picking && page === 'matrix',
    startPicking: () => {
      if (page === 'matrix') setPicking(true)
    },
    cancelPicking: () => setPicking(false),
  }
}
