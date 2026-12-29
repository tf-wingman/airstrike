import { useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from 'react'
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
  X,
} from 'lucide-react'
import type { Agent, Message, SpecMatrix } from '../../generated'
import { Button, Empty, IconButton, Notice, PageHeader, Status, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Output } from '../execution/output'
import { count } from '../resources/shared'
import { editRestriction } from './Revisions'
import { AgentEditor, ProviderSetup, availability, useProviders } from './Providers'
import { agentManifest, chatRole, providerName } from './definitions'
import {
  approvalChoices,
  availableModes,
  bodyOf,
  draftFor,
  modeFor,
  requestEffect,
  starterFor,
  withContext,
  type Mode,
} from './chatModes'
import { useRead } from './useRead'
import { Transcript } from './Transcript'

function MatrixReview({ matrix }: { matrix: SpecMatrix }) {
  const { navigate } = useWorkspace()
  const totals = useMemo(() => {
    const counts = { required: 0, off: 0, not_applicable: 0 }
    for (const variant of matrix.variants) {
      for (const intent of Object.values(variant.cells)) counts[intent]++
    }
    const total = matrix.variants.length * matrix.columns.length
    return {
      ...counts,
      undecided: total - counts.required - counts.off - counts.not_applicable,
    }
  }, [matrix])
  return (
    <div className="agents-compact">
      <span>
        {count(matrix.variants.length, 'variant')} · {count(matrix.columns.length, 'column')} ·{' '}
        {totals.required} ticked
        {' · '}
        {totals.off} unticked · {totals.not_applicable} inapplicable · {totals.undecided} undecided
      </span>
      <button
        type="button"
        className="agents-inline"
        onClick={() => navigate('matrix', undefined, JSON.stringify({ matrix: matrix.key }))}
      >
        Open Spec Matrix
      </button>
    </div>
  )
}

function Thread({ agent }: { agent: Agent }) {
  const {
    target,
    catalog,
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
  const { problem, reason } = availability(agent, discovery)
  const role = catalog.roles.filter(agentManifest).find((item) => item.key === agent.role)
  const editable = canWrite && role
  const [editing, setEditing] = useState(false)
  function settings() {
    if (editable) setEditing(true)
    else navigate('agents', agent.key)
  }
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
    const approval = route.sub?.match(
      /^~approve-(program|matrix)~([a-zA-Z0-9][a-zA-Z0-9._-]{0,63})~([1-9]\d{0,9})$/,
    )
    if (approval && isOwner && agent.role === 'coordinator')
      return '/approve ' + approval[1] + ' ' + approval[2] + ' @' + approval[3]
    const discover = modes.find((m) => m.command === '/discover')
    return route.sub === '~discover' && discover ? starterFor(discover, agent.role) : ''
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
  const iterating = active?.role === 'user' && modeFor(active.content).command === '/iterate'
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
  const choices = approving ? approvalChoices(definition, isOwner) : []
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
    (mode.command !== '/iterate' && !bodyOf(draft))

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
    setDraft(starterFor(example, agent.role))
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
          <IconButton label="Agent settings" icon={Settings2} onClick={settings} />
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
              {modes
                .filter((m, i) => i < 3 || m.command === '/iterate')
                .map((example) => (
                  <button
                    key={example.title}
                    className="spread"
                    type="button"
                    disabled={!canWrite || !!request}
                    onClick={() => insertExample(example)}
                  >
                    <span>{starterFor(example, agent.role)}</span>
                    <ArrowUpRight size={16} aria-hidden />
                  </button>
                ))}
            </div>
          </div>
        )}
        <Transcript messages={messages} name={agent.name} />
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
                <button type="button" className="agents-inline" onClick={settings}>
                  {editable ? 'Edit Agent' : 'Inspect Agent'}
                </button>
                {reason === 'provider' && !agent.disabled && (
                  <ProviderSetup provider={agent.provider} />
                )}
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
                <Status
                  status={active.status}
                  label={(iterating ? 'Iteration ' : 'Turn ') + active.status}
                />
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
        {iterating && (
          <span className="small-text muted">
            Interrupt stops iteration. Manage accepted jobs separately in{' '}
            <button type="button" className="agents-inline" onClick={() => navigate('runs')}>
              Runs
            </button>
            .
          </span>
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
                <option value="">
                  {choices.length
                    ? 'Choose a detail to approve'
                    : 'No eligible details in this revision'}
                </option>
                {choices.map(({ kind, entry }) => (
                  <option key={kind + ' ' + entry.key} value={kind + ' ' + entry.key}>
                    {kind} · {entry.name} · {entry.key}
                    {entry.origin === 'approved' && ' · Approved'}
                  </option>
                ))}
              </select>
              {drifted && (
                <Notice tone="warning">
                  Revision changed. Select the detail again to review its current definition.
                </Notice>
              )}
              {!drifted && (extra || (key && !choice)) && (
                <Notice tone="warning">
                  Choose one eligible detail from the list for this Target revision.
                </Notice>
              )}
              {!drifted && choice && !extra && (
                <details>
                  <summary>
                    Review {choice.entry.name} in Target revision {revision}
                  </summary>
                  {'variants' in choice.entry ? (
                    <MatrixReview matrix={choice.entry} />
                  ) : (
                    <pre className="agents-code">
                      <Output text={JSON.stringify(choice.entry, null, 2)} />
                    </pre>
                  )}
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
      {editing && role && (
        <AgentEditor
          initial={agent}
          role={role}
          creating={false}
          discovery={discovery}
          onClose={() => setEditing(false)}
        />
      )}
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
                    {agent.disabled && ' · Suspended'}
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
