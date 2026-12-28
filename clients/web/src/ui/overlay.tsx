import { useId, useLayoutEffect, useRef, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { X } from 'lucide-react'

type DialogProps = {
  title: string
  description?: ReactNode
  children: ReactNode
  footer?: ReactNode
  onClose: () => void
  wide?: boolean
  busy?: boolean
}

function Overlay({
  title,
  description,
  onClose,
  children,
  footer,
  wide,
  busy,
  drawer,
}: DialogProps & { drawer?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  const descriptionId = useId()
  useLayoutEffect(() => {
    const dialog = ref.current!
    if (dialog.showModal) dialog.showModal()
    else dialog.setAttribute('open', '')
    return () => dialog.close?.()
  }, [])

  return createPortal(
    <dialog
      ref={ref}
      className={`overlay${wide ? ' wide' : ''}${drawer ? ' drawer' : ''}`}
      aria-modal="true"
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      aria-busy={busy}
      onSubmit={(event) => event.stopPropagation()}
      onClick={(event) => {
        event.stopPropagation()
        if (!busy && event.target === event.currentTarget) onClose()
      }}
      onCancel={(event) => {
        event.preventDefault()
        if (!busy) onClose()
      }}
    >
      <div className="overlay-inner">
        <header>
          <div>
            <h2 id={titleId}>{title}</h2>
            {description && (
              <div id={descriptionId} className="muted">
                {description}
              </div>
            )}
          </div>
          <button
            type="button"
            className="btn quiet icon"
            disabled={busy}
            onClick={onClose}
            aria-label="Close"
            title="Close"
          >
            <X aria-hidden size={18} />
          </button>
        </header>
        <div className="overlay-body">{children}</div>
        {footer && <footer>{footer}</footer>}
      </div>
    </dialog>,
    document.body,
  )
}

export function Dialog(props: DialogProps) {
  return <Overlay {...props} />
}

export function Drawer(props: DialogProps) {
  return <Overlay {...props} drawer />
}
