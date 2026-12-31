import { ArrowUp, CornerDownLeft, ImagePlus, PanelRightClose, X } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { message } from '../api'
import type { ChatProps } from '../types'
import { ContextLabel, Exchange } from './Exchange'
import { captureRegion } from './region'
import { useConversation } from './useConversation'
import './chat.css'

function suggestions({page, context}: ChatProps) {
  if (context.variant) return ['What does this variant verify?', 'Which check would catch a regression?']
  if (context.case_id) return ['Explain this case.', 'Which expected results are missing?']
  if (page === 'suites') return ['What do these suites cover?', 'Which cases need review?']
  if (page === 'runs') return [
    context.run ? 'What did this run verify?' : 'Which runs need review?',
    'Which checks still need evidence?',
  ]
  return ['What risks does the plan cover?', 'What is outside the test scope?']
}

/** Keep the panel mounted on collapse, but isolate every product's work. */
export function Coordinator(props: ChatProps) {
  return <Conversation key={props.product.id} {...props} />
}

function Conversation(props: ChatProps) {
  const {product, page, context, navigate, onClose, open} = props
  const input = useRef<HTMLTextAreaElement>(null)
  const log = useRef<HTMLDivElement>(null)
  const following = useRef(true)
  const [text, setText] = useState('')
  const [image, setImage] = useState<{url: string; target: string}>()
  const [notice, setNotice] = useState('')
  const target = JSON.stringify([page, context])

  const sent = useCallback(() => {
    setText('')
    setImage(undefined)
    setNotice('')
    following.current = true
  }, [])
  const chat = useConversation(props, sent)
  const locked = chat.busy || !!chat.uncertain
  const last = chat.turns?.at(-1)

  useEffect(() => {
    if (image && image.target !== target) {
      setImage(undefined)
      setNotice('Layout removed because the selection changed.')
    }
  }, [image, target])

  useEffect(() => {
    const viewport = log.current
    if (!open || !viewport || !last) return
    // A preview or a multiline draft can shrink the log. Follow the reply
    // while the user is at the end. Leave older messages in place on scroll.
    const reveal = () => {
      if (!following.current) return
      const latest = viewport.querySelector<HTMLElement>('.chat-exchange:last-child .chat-reply')
      viewport.scrollTop = latest ? latest.offsetTop - 12 : viewport.scrollHeight
    }
    reveal()
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(reveal)
    observer.observe(viewport)
    return () => observer.disconnect()
  }, [open, last?.id, last?.status])

  function attach() {
    try {
      const url = captureRegion()
      if (url.length > 1024 * 1024) throw new Error('The layout exceeds 1 MiB. Reduce the visible area.')
      setImage({url, target})
      setNotice('')
    } catch (reason) {
      setNotice(message(reason))
    }
  }

  const tooLong = new TextEncoder().encode(text.trim()).length > 12 * 1024
  const canSend = chat.turns && !locked && !chat.pending && text.trim() && !tooLong
  function submit() {
    if (!canSend) return
    chat.send(text, image?.target === target ? image.url : undefined)
    input.current?.focus()
  }

  return <div className="coordinator panel" hidden={!open}>
    <header className="chat-heading">
      <div>
        <h2>Coordinator</h2>
        <button className="icon-button" onClick={onClose} aria-label="Close Coordinator" title="Close Coordinator">
          <PanelRightClose aria-hidden />
        </button>
      </div>
      <ContextLabel context={context} page={page} product={product.name} />
      {context.dirty && <p role="status">Unsaved edits. Save them before you request changes.</p>}
    </header>
    <div className="chat-log" role="log" aria-label="Conversation" ref={log} tabIndex={0}
      onScroll={event => {
        const view = event.currentTarget
        following.current = view.scrollHeight - view.clientHeight - view.scrollTop < 36
      }}>
      {!chat.turns && !chat.error && <p role="status">Loading conversation…</p>}
      {chat.turns?.length === 0 && <div className="chat-start">
        <p>Ask about {product.name} or edit a suite or test description.</p>
        {!text && suggestions(props).map(prompt => <button key={prompt} className="ghost"
          disabled={locked} onClick={() => { setText(prompt); input.current?.focus() }}>
          {prompt}<CornerDownLeft aria-hidden />
        </button>)}
      </div>}
      {chat.turns?.map(turn => <Exchange key={turn.id} turn={turn} product={product.name}
        navigate={navigate} control={chat.control} dirty={!!context.dirty} busy={locked} />)}
    </div>
    <form className="chat-composer" onSubmit={event => { event.preventDefault(); submit() }}>
      {chat.error && <div className="chat-alert" role="alert">
        <span>{chat.error}</span>
        <button className="link" type="button" onClick={chat.retry}>
          {chat.uncertain ? 'Check status' : !chat.turns || chat.pending ? 'Retry' : 'Dismiss'}
        </button>
      </div>}
      {notice && <div className="chat-alert" role="status">
        <span>{notice}</span>
        <button className="link" type="button" onClick={() => setNotice('')}>Dismiss</button>
      </div>}
      {image && <figure>
        <img src={image.url} alt="Layout preview with values hidden" />
        <figcaption>Only the layout and standard labels will be sent.</figcaption>
        <button type="button" className="icon-button small" disabled={locked} aria-label="Remove layout"
          onClick={() => setImage(undefined)}><X aria-hidden /></button>
      </figure>}
      {tooLong && <p role="alert">Shorten the message to 12 KiB or less.</p>}
      <textarea ref={input} rows={3} aria-label="Message Coordinator" placeholder="Message Coordinator…"
        aria-describedby="chat-keys" value={text} readOnly={locked} onChange={event => setText(event.target.value)}
        onKeyDown={event => {
          if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault()
            submit()
          }
        }} />
      <span id="chat-keys" className="sr-only">Enter sends the message. Shift and Enter add a new line.</span>
      <div className="chat-actions">
        <button type="button" className="ghost" disabled={locked} onClick={attach}
          title="Preview the workspace layout with values hidden">
          <ImagePlus aria-hidden />{image ? 'Refresh layout' : 'Attach layout'}
        </button>
        <button type="submit" className="primary" disabled={!canSend}>
          Send<ArrowUp aria-hidden />
        </button>
      </div>
    </form>
  </div>
}
