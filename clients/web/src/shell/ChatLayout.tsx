import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { PanelRight, PanelRightClose } from 'lucide-react'
import { useChatDock } from './chatDock'
import './chat-layout.css'

const shortcut = 'Ctrl / ⌘ Shift L'
const widthKey = 'airstrike.chat.width'
const minimum = 332
const maximum = 640
const defaultWidth = 388
const drawer = '(max-width: 999px)'
const clamp = (width: number) =>
  Math.round(Math.max(minimum, Math.min(maximum, window.innerWidth - 640, width)))

function initialWidth() {
  try {
    const saved = Number(sessionStorage.getItem(widthKey))
    if (saved >= minimum && saved <= maximum) return saved
  } catch {
    // A temporary width works without storage.
  }
  return defaultWidth
}

export function ChatToggle() {
  const dock = useChatDock()
  const Icon = dock.open ? PanelRightClose : PanelRight
  return (
    <button
      type="button"
      id="chat-toggle"
      aria-label={dock.open ? 'Hide chat' : 'Open chat'}
      aria-keyshortcuts="Control+Shift+l Meta+Shift+l"
      title={`${dock.open ? 'Hide' : 'Open'} chat · ${shortcut}`}
      className="btn quiet chat-toggle"
      aria-expanded={dock.open}
      aria-controls="chat-sidebar"
      onClick={dock.open ? dock.close : dock.resume}
    >
      <Icon size={17} aria-hidden />
      <span>Chat</span>
    </button>
  )
}

function Grip({ width, resize }: { width: number; resize: (w: number) => void }) {
  const drag = useRef<{ x: number; width: number } | null>(null)
  return (
    <div
      className="chat-grip"
      role="separator"
      aria-label="Resize chat"
      aria-orientation="vertical"
      aria-controls="chat-sidebar"
      aria-valuemin={minimum}
      aria-valuemax={clamp(maximum)}
      aria-valuenow={clamp(width)}
      tabIndex={0}
      title="Drag to resize · Double-click to reset"
      onPointerDown={(e) => {
        if (e.button !== 0) return
        e.currentTarget.setPointerCapture(e.pointerId)
        drag.current = { x: e.clientX, width: clamp(width) }
      }}
      onPointerMove={(e) => {
        if (drag.current && e.currentTarget.hasPointerCapture(e.pointerId))
          resize(clamp(drag.current.width + drag.current.x - e.clientX))
      }}
      onLostPointerCapture={() => {
        drag.current = null
      }}
      onDoubleClick={() => resize(defaultWidth)}
      onKeyDown={(e) => {
        if (e.key === 'ArrowLeft') resize(clamp(clamp(width) + 24))
        else if (e.key === 'ArrowRight') resize(clamp(clamp(width) - 24))
        else if (e.key === 'Home') resize(minimum)
        else if (e.key === 'End') resize(clamp(maximum))
        else return
        e.preventDefault()
      }}
    />
  )
}

// One mounted conversation survives page changes, resizing and collapsing.
// Narrow layouts use the same DOM in a modal so the browser manages focus.
export function ChatLayout({ children, chat }: { children: ReactNode; chat: ReactNode }) {
  const dock = useChatDock()
  const [loaded, setLoaded] = useState(dock.open)
  const [width, setWidth] = useState(initialWidth)
  const [small, setSmall] = useState(() => !!window.matchMedia?.(drawer).matches)
  const panel = useRef<HTMLDialogElement>(null)
  const visible = dock.open && !(small && dock.picking)
  const wasOpen = useRef(false)
  useEffect(() => {
    const breakpoint = window.matchMedia?.(drawer)
    if (!breakpoint) return
    const measure = () => setSmall(breakpoint.matches)
    breakpoint.addEventListener('change', measure)
    return () => breakpoint.removeEventListener('change', measure)
  }, [])
  useEffect(() => {
    try {
      sessionStorage.setItem(widthKey, String(width))
    } catch {
      // Ignore storage restrictions.
    }
  }, [width])
  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing || event.repeat) return
      if (document.querySelector('dialog[open]:not(#chat-sidebar)')) return
      if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.key.toLowerCase() === 'l') {
        event.preventDefault()
        if (dock.open) dock.close()
        else dock.resume()
      }
    }
    window.addEventListener('keydown', keydown)
    return () => window.removeEventListener('keydown', keydown)
  }, [dock])
  useLayoutEffect(() => {
    const element = panel.current!
    if (visible) {
      setLoaded(true)
      if (small && element.showModal) element.showModal()
      else element.setAttribute('open', '')
    } else if (wasOpen.current && !dock.picking) {
      document.getElementById('chat-toggle')?.focus({ preventScroll: true })
    }
    wasOpen.current = visible
    return () => {
      if (element.open) element.close?.()
      element.removeAttribute('open')
    }
  }, [visible, small, dock.picking])
  return (
    <div
      className="chat-layout"
      data-docked={(visible && !small) || undefined}
      style={{ '--chat-width': width + 'px' } as CSSProperties}
    >
      <div className="chat-workspace">{children}</div>
      <dialog
        id="chat-sidebar"
        role={small ? 'dialog' : 'complementary'}
        aria-label="Chat"
        aria-modal={small}
        ref={panel}
        onCancel={(e) => {
          e.preventDefault()
          if (!dock.picking) dock.close()
        }}
        onKeyDown={(e) => {
          if (
            e.key === 'Escape' &&
            !small &&
            !dock.picking &&
            !e.nativeEvent.isComposing &&
            !e.defaultPrevented
          ) {
            e.preventDefault()
            dock.close()
          }
        }}
        onClick={(e) => {
          if (small && e.target === e.currentTarget) dock.close()
        }}
      >
        {!small && <Grip width={width} resize={setWidth} />}
        {(loaded || visible) && chat}
      </dialog>
    </div>
  )
}
