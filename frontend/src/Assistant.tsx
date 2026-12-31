import { useEffect, useRef, useState } from 'react'
import {
  ArrowUp,
  ArrowUpRight,
  ChartNoAxesColumn,
  ListPlus,
  Play,
  Sparkles,
  X,
  RotateCcw,
} from 'lucide-react'
import { api, type Action, type Answer, type Detail, type Workspace } from './api'

const prompts = [
  [Play, 'Suggest a test run'],
  [ChartNoAxesColumn, 'Summarize the latest run'],
  [ListPlus, 'Design a new test case'],
] as const
type Message = Answer & { user?: boolean }

export function Assistant({
  data,
  compose,
  focus,
  clear,
  visible,
  close,
  review,
}: {
  data: Workspace
  compose?: { prompt: string }
  focus?: Detail
  clear: () => void
  visible: boolean
  close: () => void
  review: (action: Action) => void
}) {
  const [log, save] = useState<Message[]>([])
  const [text, write] = useState('')
  const [pending, wait] = useState(false)
  const editor = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    if (!compose) return
    write(compose.prompt)
    editor.current?.focus()
  }, [compose])
  const stream = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (visible) stream.current?.scrollTo(0, stream.current.scrollHeight)
  }, [log, pending, visible])
  async function ask(question: string) {
    if (!question.trim() || pending) return
    const messages = log
      .slice(-6)
      .map((m) => (m.user ? 'User' : 'Assistant') + ' ' + m.message.slice(0, 1600))
    save((old) => [...old, { user: true, message: question.trim() }])
    write('')
    wait(true)
    try {
      const reply = await api<Answer>('chat', { question, messages, result: focus?.id })
      save((old) => [...old, reply])
    } catch (e) {
      save((old) => [...old, { message: (e as Error).message }])
    } finally {
      wait(false)
    }
  }
  return (
    <aside hidden={!visible} aria-label="Assistant">
      <div className="aside-title">
        <Sparkles size={17} />
        <strong>Assistant</strong>
        {log.length > 0 && (
          <button
            className="icon"
            disabled={pending}
            onClick={() => {
              save([])
              clear()
            }}
            title="New conversation"
            aria-label="New conversation"
          >
            <RotateCcw />
          </button>
        )}
        <button className="icon" onClick={close} aria-label="Close assistant">
          <X />
        </button>
      </div>
      <div className="stream" ref={stream} aria-live="polite">
        {!log.length ? (
          <div className="welcome">
            <div className="emblem">
              <Sparkles strokeWidth={1.6} size={30} />
            </div>
            <h2>Ask AirStrike</h2>
            <div className="prompts">
              {prompts.map(([Icon, q]) => (
                <button key={q} onClick={() => ask(q)}>
                  <Icon size={16} />
                  {q}
                  <ArrowUpRight size={15} />
                </button>
              ))}
            </div>
          </div>
        ) : (
          log.map((entry, i) => {
            const action = entry.action
            const items = action?.kind === 'enable' ? data.methods : data.cases
            return (
              <div className={entry.user ? 'user' : 'answer'} key={i}>
                <div>{entry.message}</div>
                {action && i === log.length - 1 && (
                  <div className="suggestion">
                    {action.kind === 'draft' && <p>{action.preview.name}</p>}
                    {action.kind === 'draft' &&
                    data.cases.some(
                      (t) => t.key === action.preview.key && t.version >= action.preview.version,
                    ) ? (
                      <strong>Saved to test cases</strong>
                    ) : (
                      <>
                        {items
                          .filter((item) => action.keys.includes(item.key))
                          .map((item) => (
                            <p key={item.key}>{item.name}</p>
                          ))}
                        <button className="secondary" onClick={() => review(action)}>
                          {action.kind === 'draft'
                            ? 'Review draft'
                            : action.kind === 'run'
                              ? 'Review run'
                              : action.kind === 'enable'
                                ? 'Review methods'
                                : 'Review cases'}
                          <ArrowUpRight />
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>
            )
          })
        )}
        {pending && <div className="answer waiting">Thinking…</div>}
      </div>
      <form
        className="composer"
        onSubmit={(e) => {
          e.preventDefault()
          ask(text)
        }}
      >
        {focus && (
          <div className="focus">
            <button className="icon" aria-label="Remove evidence" onClick={clear} type="button">
              <X />
            </button>
            <strong>{focus.test.name}</strong>
            <p>
              {focus.host.name} · {focus.test.resource?.name}
            </p>
            <button
              type="button"
              disabled={pending}
              className="link"
              onClick={() =>
                ask(
                  'Investigate this result. Separate evidence from hypotheses and recommend one next action. Preserve the expected behavior.',
                )
              }
            >
              Investigate result
            </button>
          </div>
        )}
        <div className="compose-box">
          <textarea
            ref={editor}
            aria-label="Ask AirStrike"
            value={text}
            maxLength={1000}
            onChange={(e) => write(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault()
                ask(text)
              }
            }}
            placeholder={'Ask about ' + data.name + ' tests…'}
            rows={2}
          />
          <button className="send" disabled={pending || !text.trim()} aria-label="Send message">
            <ArrowUp size={17} />
          </button>
        </div>
        <p>Codex receives your chat, inventory, recent runs{focus ? ' and selected evidence' : ''}.</p>
      </form>
    </aside>
  )
}
