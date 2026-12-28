import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import {
  ArrowDown,
  ArrowLeft,
  ArrowUpRight,
  Bot,
  MessageSquare,
  RefreshCw,
  Send,
  Settings2,
  Square,
  UserRound,
  X,
} from 'lucide-react'
import type { Agent, Message } from '../../generated'
import {
  Button,
  Empty,
  IconButton,
  Notice,
  PageHeader,
  Status,
  errorMessage,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { Output } from '../execution/output'
import { editRestriction } from './Revisions'
import { availability, useProviders } from './Providers'
import { chatRole, providerName } from './definitions'
import {
  availableModes,
  bodyOf,
  draftFor,
  modeFor,
  referenceMarker,
  requestEffect,
  withContext,
  type Mode,
} from './chatModes'
import { useRead } from './useRead'
import './chat.css'

function Entry({ message, agent }: { message: Message; agent: Agent }) {
  const { me } = useWorkspace()
  const user = message.role === 'user'
  const Icon = user ? UserRound : Bot
  const name = user
    ? message.actor === me.id
      ? 'You'
      : 'Target member'
    : message.role === 'system'
      ? 'AirStrike'
      : agent.name
  const split = user ? message.content.indexOf(referenceMarker) : -1
  const body = split < 0 ? message.content : message.content.slice(0, split)
  return (
    <article className="agents-entry">
      <span className={'agents-author' + (user ? '' : ' agents-author-agent')}>
        <Icon size={16} aria-hidden />
      </span>
      <div className="agents-compact">
        <div className="toolbar small-text muted">
          <strong>{name}</strong>
          <time dateTime={message.created_at}>{timestamp(message.created_at)}</time>
          {message.status !== 'completed' && <Status status={message.status} />}
        </div>
        {body && (
          <div className="agents-message">
            <Output text={body} />
          </div>
        )}
        {split >= 0 && (
          <details className="small-text muted">
            <summary>Attached context</summary>
            <pre className="agents-code">
              <Output text={message.content.slice(split + referenceMarker.length)} />
            </pre>
          </details>
        )}
        {message.error && (
          <Notice tone="danger">
            <Output text={message.error} />
          </Notice>
        )}
        {!user && message.model && (
          <div className="small-text muted">
            {message.model} · {message.effort || 'Effort unreported'}
          </div>
        )}
        {message.status === 'uncertain' && (
          <Notice tone="warning">
            Check for effects in Target history before sending another request.
          </Notice>
        )}
      </div>
    </article>
  )
}

function Thread({ agent }: { agent: Agent }) {
  const {
    target,
    me,
    isOwner,
    snapshot: { definition },
    revision,
    api,
    eventTick,
    canWrite,
    stale,
    route,
    navigate,
    chatContext,
    clearChatContext,
  } = useWorkspace()
  const discovery = useProviders()
  const { problem } = availability(agent, discovery)
  const thread = useRead(
    target.id + '/' + agent.key,
    (signal) => api.messages(agent.key, signal),
    eventTick,
  )
  const messages =
    thread.data?.filter((m) => m.target_id === target.id && m.agent === agent.key) ?? []
  const modes = availableModes(agent.role)
  const [draftRevision, setDraftRevision] = useState(revision)
  const [draft, updateDraft] = useState(() => {
    const discover = modes.find((m) => m.command === '/discover')
    return route.sub === '~discover' && discover ? draftFor(discover, discover.example) : ''
  })
  function setDraft(value: string) {
    updateDraft(value)
    setDraftRevision(revision)
  }
  const [request, setRequest] = useState<'send' | 'interrupt'>()
  const [receipt, setReceipt] = useState<Message>()
  const [stopRequested, setStopRequested] = useState<string>()
  const [error, setError] = useState('')
  const [following, setFollowing] = useState(true)
  const log = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLTextAreaElement>(null)
  const controller = useRef<AbortController | null>(null)
  const received = !receipt || messages.some((m) => m.id === receipt.id)
  if (receipt && !received) messages.push(receipt)
  const latest = messages.at(-1)
  const active = messages.findLast((m) => ['queued', 'running'].includes(m.status))
  const interruptIssue =
    editRestriction(canWrite, stale) ??
    (active && active.actor !== me.id && !isOwner
      ? 'Only the sender or a Target owner can interrupt this turn.'
      : undefined) ??
    (thread.error ? 'Refresh the conversation before interrupting.' : undefined)
  const needsRefresh = !!active || !received
  const mode = modeFor(draft)
  const supported = modes.includes(mode)
  const changes = !!mode.command && mode.command !== '/review'
  const approving = mode.command === '/approve' && supported
  const choices = approving
    ? [
        ...definition.actions.map((entry) => ({ kind: 'action', entry })),
        ...definition.behaviors.map((entry) => ({ kind: 'behavior', entry })),
        ...definition.cases.map((entry) => ({ kind: 'case', entry })),
      ]
    : []
  const [kind, key, suppliedRevision, extra] = bodyOf(draft).split(/\p{White_Space}+/u)
  const choice = choices.find((item) => item.kind === kind && item.entry.key === key)
  const drifted =
    draftRevision !== revision || (!!suppliedRevision && suppliedRevision !== '@' + revision)
  const restriction =
    editRestriction(canWrite, stale) ??
    (agent.disabled ? 'This Agent is suspended.' : approving ? undefined : problem)
  const blocked =
    !!restriction ||
    (approving && (!choice || drifted || !!extra)) ||
    !!thread.error ||
    !thread.data ||
    !!request ||
    needsRefresh ||
    !supported ||
    !bodyOf(draft)

  useEffect(() => () => controller.current?.abort(), [])
  useEffect(() => {
    if (!needsRefresh || stale) return
    const timer = window.setInterval(thread.reload, 4000)
    return () => window.clearInterval(timer)
  }, [needsRefresh, stale, thread.reload])

  useLayoutEffect(() => {
    if (messages.length && following && log.current)
      log.current.scrollTop = log.current.scrollHeight
  }, [following, latest?.id, latest?.updated_at, latest?.content, messages.length])

  function insertExample(example: Mode) {
    setDraft(draftFor(example, example.example))
    setError('')
    input.current?.focus()
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (controller.current || blocked) return
    const prompt = approving ? '/approve ' + kind + ' ' + key + ' @' + revision : draft
    const content = withContext(prompt, chatContext)
    if (content.includes('\0') || new TextEncoder().encode(content).length > 65536) {
      return setError('Use plain text up to 64 KiB, including attached context.')
    }
    const operation = new AbortController()
    controller.current = operation
    setError('')
    setRequest('send')
    try {
      const result = await api.sendMessage({ agent: agent.key, content }, operation.signal)
      if (operation.signal.aborted) return
      if (result.target_id !== target.id || result.agent !== agent.key)
        throw new Error('The response did not match this conversation. Refresh to reconcile it.')
      setReceipt(result)
      setDraft('')
      setFollowing(true)
      if (chatContext) clearChatContext()
    } catch (cause) {
      if (!operation.signal.aborted) setError(errorMessage(cause))
    } finally {
      if (!operation.signal.aborted) {
        controller.current = null
        setRequest(undefined)
        thread.reload()
      }
    }
  }

  async function interrupt() {
    if (controller.current || interruptIssue || !active || stopRequested === active.id) return
    const operation = new AbortController()
    controller.current = operation
    setRequest('interrupt')
    setError('')
    try {
      await api.interrupt(agent.key, operation.signal)
      if (!operation.signal.aborted) setStopRequested(active.id)
    } catch (cause) {
      if (!operation.signal.aborted) setError(errorMessage(cause))
    } finally {
      if (!operation.signal.aborted) {
        controller.current = null
        setRequest(undefined)
        thread.reload()
      }
    }
  }

  return (
    <div className="agents-conversation">
      <div className="agents-thread-head spread">
        <div className="toolbar small-text">
          <span className="mono">{agent.key}</span>
          <span className="muted">
            {providerName[agent.provider]} · {agent.model} · {agent.effort || 'Provider default'}
          </span>
        </div>
        <div className="row">
          <IconButton
            label="Refresh thread and models"
            icon={RefreshCw}
            busy={thread.loading || discovery.loading}
            onClick={() => {
              thread.reload()
              discovery.reload()
            }}
          />
          <IconButton
            label="Agent settings"
            icon={Settings2}
            onClick={() => navigate('agents', agent.key)}
          />
        </div>
      </div>
      <div
        ref={log}
        className="agents-transcript"
        role="log"
        aria-label="Conversation"
        tabIndex={0}
        onScroll={(event) => {
          const el = event.currentTarget
          setFollowing(!messages.length || el.scrollHeight - el.scrollTop - el.clientHeight < 48)
        }}
      >
        {!thread.data && thread.loading && <p className="muted">Loading conversation…</p>}
        {thread.data && !messages.length && (
          <div className="agents-starters">
            <MessageSquare size={24} aria-hidden />
            <h2>Ask {agent.name}</h2>
            <p className="muted">Choose a starting point or write your own request.</p>
            <div className="agents-roles">
              {modes.slice(0, 3).map((example) => (
                <button
                  key={example.title}
                  className="spread"
                  type="button"
                  disabled={!canWrite || !!request}
                  onClick={() => insertExample(example)}
                >
                  <span>{example.example}</span>
                  <ArrowUpRight size={16} aria-hidden />
                </button>
              ))}
            </div>
          </div>
        )}
        {messages.map((message) => (
          <Entry key={message.id} message={message} agent={agent} />
        ))}
      </div>
      <div className="agents-chat-bottom agents-compact">
        {!following && (
          <Button small className="agents-jump" icon={ArrowDown} onClick={() => setFollowing(true)}>
            Jump to latest
          </Button>
        )}
        {thread.error && (
          <Notice tone="warning">
            {thread.error}{' '}
            <Button small onClick={thread.reload}>
              Retry
            </Button>
          </Notice>
        )}
        {restriction && (
          <Notice tone="warning">
            {restriction}
            {canWrite && !discovery.loading && (
              <>
                {' '}
                <button
                  type="button"
                  className="agents-inline"
                  onClick={() => navigate('agents', agent.key)}
                >
                  Inspect Agent
                </button>
              </>
            )}
          </Notice>
        )}
        {error && <Notice tone="danger">{error}</Notice>}
        {active && (
          <div className="spread">
            <span role="status">
              {stopRequested === active.id ? (
                'Interrupt requested. Waiting for confirmation…'
              ) : (
                <Status status={active.status} label={'Turn ' + active.status} />
              )}
            </span>
            <Button
              small
              icon={Square}
              busy={request === 'interrupt'}
              disabled={!!interruptIssue || !!request || stopRequested === active.id}
              title={interruptIssue}
              onClick={interrupt}
            >
              Interrupt
            </Button>
          </div>
        )}
        {active && interruptIssue && canWrite && (
          <span className="small-text muted">{interruptIssue}</span>
        )}
        <form className="agents-compose" onSubmit={submit}>
          {chatContext && (
            <div className="row agents-attached">
              <details>
                <summary>Attached context · reference only</summary>
                <pre className="agents-code">
                  <Output text={chatContext} />
                </pre>
              </details>
              <IconButton
                label="Remove context"
                small
                icon={X}
                disabled={!!request}
                onClick={clearChatContext}
              />
            </div>
          )}
          {approving && (
            <div className="agents-compact agents-approval">
              <select
                aria-label="Detail to approve"
                value={choice && !drifted && !extra ? kind + ' ' + key : ''}
                disabled={!canWrite || !!request}
                onChange={(e) => {
                  setDraft('/approve ' + e.target.value)
                  setError('')
                }}
              >
                <option value="">Choose an action, behavior or case</option>
                {choices.map(({ kind, entry }) => (
                  <option key={kind + entry.key} value={kind + ' ' + entry.key}>
                    {kind} · {entry.name} · {entry.key}
                  </option>
                ))}
              </select>
              {drifted && (
                <Notice tone="warning">
                  Revision changed. Select the detail again to review its current definition.
                </Notice>
              )}
              {!drifted && choice && !extra && (
                <details>
                  <summary>
                    Review {choice.entry.name} in Target revision {revision}
                  </summary>
                  <pre className="agents-code">
                    <Output text={JSON.stringify(choice.entry, null, 2)} />
                  </pre>
                </details>
              )}
            </div>
          )}
          <textarea
            ref={input}
            rows={3}
            value={draft}
            aria-label="Message"
            placeholder={'Message ' + agent.name + '…'}
            onChange={(e) => {
              setDraft(e.target.value)
              setError('')
            }}
            readOnly={!canWrite || !!request}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && !e.nativeEvent.isComposing) {
                e.preventDefault()
                e.currentTarget.form?.requestSubmit()
              }
            }}
          />
          <div className="toolbar agents-compose-tools">
            <select
              aria-label="Request mode"
              value={mode.command}
              disabled={!canWrite || !!request}
              onChange={(e) => {
                const next = modes.find((m) => m.command === e.target.value)
                if (next) setDraft(draftFor(next, bodyOf(draft)))
                input.current?.focus()
              }}
            >
              {!supported && (
                <option value={mode.command} disabled>
                  Unsupported
                </option>
              )}
              {modes.map((m) => (
                <option value={m.command} key={m.title}>
                  {m.title}
                </option>
              ))}
            </select>
            <span className={'small-text ' + (changes ? 'agents-effect' : 'muted')} role="status">
              {supported
                ? requestEffect(mode, agent.role, isOwner)
                : 'This Agent cannot use ' + mode.command + '.'}
            </span>
            <Button
              type="submit"
              variant="primary"
              icon={Send}
              disabled={blocked}
              busy={request === 'send'}
              title={restriction || 'Send with Ctrl or Command + Enter'}
            >
              {changes && supported ? 'Send ' + mode.command : 'Send'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  )
}

export function ChatPage() {
  const { target } = useWorkspace()
  return <Chat key={target.id} />
}

function Chat() {
  const {
    snapshot: {
      definition: { agents },
    },
    route,
    navigate,
    chatContext,
  } = useWorkspace()
  const choices = agents.filter((agent) => chatRole(agent.role))
  const selected = route.id
    ? choices.find((a) => a.key === route.id)
    : choices.find((a) => a.role === 'coordinator' && !a.disabled)
  const [hasOrigin] = useState(!!chatContext)
  return (
    <section className="agents-chat">
      <PageHeader
        title="Chat"
        actions={
          <>
            {hasOrigin && (
              <Button
                className="agents-chat-button"
                aria-label="Back"
                title="Back"
                icon={ArrowLeft}
                onClick={() => window.history.back()}
              >
                <span>Back</span>
              </Button>
            )}
            {!!choices.length && (
              <select
                aria-label="Chat Agent"
                className="agents-chat-selector"
                value={selected?.key ?? ''}
                onChange={(e) => navigate('chat', e.target.value)}
              >
                {!selected && (
                  <option value="" disabled>
                    Select an Agent
                  </option>
                )}
                {choices.map((agent) => (
                  <option key={agent.key} value={agent.key}>
                    {agent.name} · {agent.key}
                  </option>
                ))}
              </select>
            )}
            <Button
              className="agents-chat-button"
              aria-label="Manage Agents"
              title="Manage Agents"
              icon={Bot}
              onClick={() => navigate('agents')}
            >
              <span>Manage Agents</span>
            </Button>
          </>
        }
      />
      {selected ? (
        <Thread key={selected.key + '/' + (route.sub ?? '')} agent={selected} />
      ) : (
        <Empty
          title={route.id ? 'Conversation unavailable' : 'No enabled Coordinator'}
          icon={MessageSquare}
          description="Enable a Coordinator to manage this Target, or choose another available Agent above."
          action={<Button onClick={() => navigate('agents')}>View Agents</Button>}
        />
      )}
    </section>
  )
}
