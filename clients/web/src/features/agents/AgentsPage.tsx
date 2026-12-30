import { Fragment, useState } from 'react'
import { Bot, ChevronDown, ChevronRight, GitFork, MessageSquare, Pencil, Plus } from 'lucide-react'
import type { Agent, Message, ProgramRole } from '../../generated'
import {
  Button,
  Drawer,
  Empty,
  Notice,
  PageHeader,
  Search,
  Status,
  timeAgo,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from './AskInChat'
import { agentManifest, chatRole, newAgent, providerName, type AgentManifest } from './definitions'
import {
  AgentEditor,
  ProviderHealth,
  availability,
  useProviders,
  type Discovery,
} from './Providers'
import { editRestriction, RevisionDiff } from './Revisions'
import { RolePicker } from './RolePicker'
import { Output } from '../execution/output'
import { availableModes, requestEffect } from './chatModes'
import { AgentRemoval } from './AgentRemoval'
import { Transcript } from './Transcript'
import { useRead } from './useRead'

const boundedRoles: Partial<Record<Agent['role'], string>> = {
  judge:
    'Read the permitted sample and return a grade or abstention. Cannot alter the case or verdict rule.',
  test_driver: 'Perform only planned interactions using the handles provided for this trial.',
  solver: 'Investigate within incident permissions. Broader manual actions need an owner decision.',
  incident_reviewer: 'Assess related incidents and propose future remedies. Cannot activate them.',
}

interface Edit {
  role: AgentManifest
  initial: Agent
  creating: boolean
}

function AgentStatus({ agent, discovery }: { agent: Agent; discovery: Discovery }) {
  if (agent.disabled) return <Status status="disabled" label="Suspended" />
  if (discovery.loading) return <Status status="pending" label="Checking" />
  const { problem, label } = availability(agent, discovery)
  return (
    <span title={problem}>
      <Status status={problem ? 'unavailable' : 'available'} label={label} />
    </span>
  )
}

function AgentDetails({
  agent,
  role,
  discovery,
  messages,
  historyIssue,
  remove,
  edit,
}: {
  agent: Agent
  role: AgentManifest
  discovery: Discovery
  messages: Message[]
  historyIssue?: string
  remove: () => void
  edit: () => void
}) {
  const {
    snapshot: { definition },
    canWrite,
    isOwner,
    stale,
    navigate,
    revision,
  } = useWorkspace()
  const { provider, model, problem } = availability(agent, discovery)
  const close = () => navigate('agents')
  const modes = availableModes(agent.role)
  const last = messages.findLast((m) => m.role === 'assistant' && m.model)
  const cases = definition.cases.filter((c) =>
    c.steps.some((s) => s.task.kind === 'agent' && s.task.agent === agent.key),
  )
  const checks = definition.behaviors.filter((b) => b.check.judge === agent.key)
  return (
    <Drawer
      title={agent.name}
      description={role.name + ' · Target revision ' + revision}
      onClose={close}
      footer={
        <>
          <Button
            variant="quiet"
            disabled={!canWrite}
            title={editRestriction(canWrite, stale)}
            onClick={remove}
          >
            Remove Agent
          </Button>
          {chatRole(agent.role) && (
            <Button
              icon={MessageSquare}
              onClick={() => {
                close()
                navigate('chat', agent.key)
              }}
            >
              Open chat
            </Button>
          )}
          <Button
            variant="primary"
            icon={Pencil}
            onClick={edit}
            disabled={!canWrite}
            title={editRestriction(canWrite, stale)}
          >
            Edit Agent
          </Button>
        </>
      }
    >
      <div className="stack agents-inspector">
        <p>{role.description}</p>
        <dl className="agents-meta">
          <dt>Agent key</dt>
          <dd>
            <code>{agent.key}</code>
          </dd>
          <dt>Invoked by</dt>
          <dd>{role.caller}</dd>
          <dt>Status</dt>
          <dd>
            <AgentStatus agent={agent} discovery={discovery} />
          </dd>
          <dt>Provider</dt>
          <dd>
            {providerName[agent.provider]} {provider?.version}
          </dd>
          <dt>Requested</dt>
          <dd>
            <code>{agent.model}</code> · {agent.effort || 'Provider default'}
          </dd>
          {model && (
            <>
              <dt>Catalog match</dt>
              <dd>
                {model.name || model.id} ·{' '}
                {model.efforts.join(', ') || 'No reasoning choices reported'}
              </dd>
            </>
          )}
          {last && (
            <>
              <dt>Last model reply</dt>
              <dd>
                {last.model || 'Model unreported'} · {last.effort || 'Effort unreported'}
              </dd>
            </>
          )}
        </dl>
        {problem && <Notice tone="warning">{problem}</Notice>}
        <AskInChat
          small
          label="Ask Coordinator about this Agent"
          focus={{ page: 'agents', kind: 'agent', key: agent.key, enabled: !agent.disabled }}
          close={close}
        />
        <section className="agents-compact">
          <h3>Permissions</h3>
          {modes.length ? (
            <dl className="agents-meta">
              {modes.map((mode) => (
                <Fragment key={mode.title}>
                  <dt>
                    <code>{mode.command || mode.title}</code>
                  </dt>
                  <dd>{requestEffect(mode, agent.role, isOwner)}</dd>
                </Fragment>
              ))}
            </dl>
          ) : (
            <p className="muted">{boundedRoles[agent.role] ?? role.description}</p>
          )}
          {!canWrite && (
            <span className="muted small-text">{editRestriction(canWrite, stale)}</span>
          )}
        </section>
        <div className="agents-compact">
          <h3>Instructions</h3>
          <pre className="agents-code">{agent.instructions || 'No custom instructions'}</pre>
          <details>
            <summary>Compare with starter instructions</summary>
            <RevisionDiff before={role.content} after={agent.instructions} />
            <code className="subtle">{role.digest}</code>
          </details>
        </div>
        {!!cases.length && (
          <div className="agents-compact">
            <h3>Test Driver for</h3>
            {cases.map((c) => (
              <button
                type="button"
                key={c.key}
                className="agents-inline"
                onClick={() => navigate('cases', c.key)}
              >
                {c.name}
              </button>
            ))}
          </div>
        )}
        {!!checks.length && (
          <div className="agents-compact">
            <h3>Judge for</h3>
            {checks.map((b) => (
              <span key={b.key}>{b.name}</span>
            ))}
          </div>
        )}
        {chatRole(agent.role) ? (
          <div className="agents-compact">
            <h3>Recent messages</h3>
            {historyIssue && <span className="muted">{historyIssue}</span>}
            {!historyIssue && !messages.length && (
              <span className="muted">No recorded messages.</span>
            )}
            {messages
              .slice(-3)
              .reverse()
              .map((message) => (
                <div key={message.id}>
                  <span className="muted small-text">
                    {timestamp(message.updated_at)} · {message.role} · {message.status}
                  </span>
                  <p className="truncate">
                    <Output text={message.error || message.content} />
                  </p>
                </div>
              ))}
          </div>
        ) : (
          <span className="muted">
            This role is invoked by {role.caller}. It has no interactive chat.
          </span>
        )}
      </div>
    </Drawer>
  )
}

// Derive delegation from the same release catalog as the Program table.
function ProgramTree({
  select,
  close,
}: {
  select: (role: AgentManifest) => void
  close: () => void
}) {
  const {
    catalog: { roles },
    navigate,
  } = useWorkspace()
  const parent = (role: ProgramRole) =>
    roles.find((r) => role.caller === r.name || role.caller === r.name + ' or user')
  function branch(role: ProgramRole) {
    const children = roles.filter((r) => parent(r) === role)
    return (
      <li key={role.key}>
        <button
          type="button"
          className="agents-name"
          onClick={() => (agentManifest(role) ? select(role) : navigate('programs', role.key))}
        >
          {role.name}
        </button>{' '}
        <span className="small-text muted">{agentManifest(role) ? 'Agent' : role.ownership}</span>
        {!!children.length && <ul>{children.map(branch)}</ul>}
      </li>
    )
  }
  return (
    <Drawer
      title="Program Tree"
      description="Who invokes each role in this release"
      onClose={close}
    >
      <div className="stack">
        {roles
          .filter((r) => !parent(r))
          .map((root) => (
            <div key={root.key} className="agents-compact">
              <span className="small-text muted">{root.caller}</span>
              <ul className="agents-tree">{branch(root)}</ul>
            </div>
          ))}
      </div>
    </Drawer>
  )
}

export function AgentsPage() {
  const { target } = useWorkspace()
  return <Agents key={target.id} />
}

function Agents() {
  const {
    target,
    snapshot: {
      definition: { agents },
    },
    catalog,
    eventTick,
    api,
    canWrite,
    stale,
    route,
    navigate,
  } = useWorkspace()
  const discovery = useProviders()
  const history = useRead(target.id, (signal) => api.messages(undefined, signal), eventTick)
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState('')
  const [expanded, setExpanded] = useState<string[]>([])
  const [picker, setPicker] = useState(false)
  const [tree, setTree] = useState(false)
  const [removing, setRemoving] = useState<Agent>()
  const [editing, setEditing] = useState<Edit>()
  const roles = catalog.roles.filter(agentManifest)
  const selected = agents.find((a) => a.key === route.id)
  const manifest = roles.find((role) => role.key === selected?.role)
  const restriction = editRestriction(canWrite, stale)
  const byAgent = new Map<string, Message[]>()
  for (const message of history.data ?? []) {
    if (message.target_id !== target.id) continue
    const items = byAgent.get(message.agent) ?? []
    items.push(message)
    byAgent.set(message.agent, items)
  }

  const liveThreads = new Set(agents.filter((a) => chatRole(a.role)).map((a) => a.key))
  const archived = Array.from(byAgent.keys()).filter((key) => !liveThreads.has(key))
  const archiveKey =
    route.id === '~archive' && route.sub && archived.includes(route.sub) ? route.sub : undefined

  function add(role: AgentManifest) {
    setPicker(false)
    const taken = [...agents, ...Array.from(byAgent.keys(), (key) => ({ key }))]
    setEditing({ role, initial: newAgent(role, taken), creating: true })
  }
  const groups = roles.flatMap((role) => {
    const entries = agents.filter((a) => a.role === role.key)
    const visible = entries.filter(
      (agent) =>
        (!filter ||
          (filter === 'suspended'
            ? agent.disabled
            : !agent.disabled && !!availability(agent, discovery).problem)) &&
        [role.name, agent.name, agent.key, providerName[agent.provider], agent.model]
          .join(' ')
          .toLowerCase()
          .includes(query.trim().toLowerCase()),
    )
    if (
      !visible.length &&
      (entries.length || filter || !role.name.toLowerCase().includes(query.trim().toLowerCase()))
    )
      return []
    return [{ role, visible }]
  })

  return (
    <>
      <PageHeader
        title="Agents"
        description={
          roles.length +
          (roles.length === 1 ? ' role · ' : ' roles · ') +
          agents.length +
          ' configured in this Target'
        }
        actions={
          <>
            <Button icon={GitFork} onClick={() => setTree(true)}>
              Program Tree
            </Button>
            <Button
              variant="primary"
              icon={Plus}
              disabled={!canWrite || !roles.length}
              title={restriction || (!roles.length ? 'No Agent roles available.' : undefined)}
              onClick={() => setPicker(true)}
            >
              New Agent
            </Button>
          </>
        }
      />
      <div className="stack">
        <ProviderHealth discovery={discovery} agents={agents} />
        <div className="toolbar">
          <Search value={query} onChange={setQuery} placeholder="Search Agents and models…" />
          <select
            aria-label="Filter Agents"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          >
            <option value="">All Agents</option>
            <option value="attention">Unavailable</option>
            <option value="suspended">Suspended</option>
          </select>
        </div>
        {history.error && (
          <Notice tone="warning">
            Activity may be out of date. {history.error}{' '}
            <Button small onClick={history.reload}>
              Retry
            </Button>
          </Notice>
        )}
        {route.id && !selected && !archiveKey && history.data && (
          <Notice tone="warning">
            This Agent is unavailable.{' '}
            <button type="button" className="agents-inline" onClick={() => navigate('agents')}>
              Show all Agents
            </button>
          </Notice>
        )}
        {!groups.length ? (
          <Empty
            icon={Bot}
            title={roles.length ? 'No matching Agents' : 'No Agent roles available'}
            description={
              roles.length
                ? 'Clear the search or change the filter.'
                : 'Reload the catalog to inspect Agent roles.'
            }
          />
        ) : (
          <div className="table-wrap">
            <table className="agents-table agents-instances" aria-label="Agent instances">
              <thead>
                <tr>
                  <th>Role</th>
                  <th>Agent</th>
                  <th className="agents-extra">Provider and model</th>
                  <th className="agents-extra">Model availability</th>
                  <th className="agents-extra">Last chat</th>
                  <th>
                    <span className="sr-only">Actions</span>
                  </th>
                </tr>
              </thead>
              {groups.map(({ role, visible }) => {
                const open = expanded.includes(role.key)
                const Arrow = open ? ChevronDown : ChevronRight
                const toggle = (
                  <button
                    type="button"
                    aria-expanded={open}
                    className="row agents-name"
                    onClick={() =>
                      setExpanded(
                        open ? expanded.filter((key) => key !== role.key) : [...expanded, role.key],
                      )
                    }
                  >
                    <Arrow size={15} aria-hidden />
                    {role.name}
                    {visible.length > 1 && (
                      <span className="small-text muted">{visible.length}</span>
                    )}
                  </button>
                )
                const addButton = (
                  <Button
                    small
                    icon={Plus}
                    disabled={!canWrite}
                    title={restriction}
                    onClick={() => add(role)}
                  >
                    Add Agent
                  </Button>
                )
                return (
                  <tbody key={role.key}>
                    {!visible.length && (
                      <tr>
                        <th scope="row">{toggle}</th>
                        <td colSpan={4} className="muted">
                          No instances
                        </td>
                        <td>{addButton}</td>
                      </tr>
                    )}
                    {visible.map((agent, index) => {
                      const last = byAgent.get(agent.key)?.at(-1)
                      const { reason } = availability(agent, discovery)
                      const fixable =
                        canWrite &&
                        (agent.disabled ||
                          ((reason === 'model' || reason === 'effort' || reason === 'provider') &&
                            discovery.data?.some((p) => p.available && p.models.length)))
                      return (
                        <tr key={agent.key}>
                          <th scope="row">
                            {index === 0 ? toggle : <span className="sr-only">{role.name}</span>}
                          </th>
                          <td>
                            <button
                              type="button"
                              className="agents-name"
                              onClick={() => navigate('agents', agent.key)}
                            >
                              {agent.name}
                            </button>
                            <div className="mono muted small-text">{agent.key}</div>
                            <div className="agents-small">
                              <AgentStatus agent={agent} discovery={discovery} />
                            </div>
                          </td>
                          <td className="agents-extra">
                            {providerName[agent.provider]} · {agent.effort || 'default'}
                            <div className="mono muted small-text">{agent.model}</div>
                          </td>
                          <td className="agents-extra">
                            <AgentStatus agent={agent} discovery={discovery} />
                          </td>
                          <td className="muted agents-extra">
                            {last ? (
                              <span title={timestamp(last.updated_at)}>
                                {timeAgo(last.updated_at)} · {last.status}
                              </span>
                            ) : chatRole(agent.role) ? (
                              history.loading || history.error ? (
                                '—'
                              ) : (
                                'No chat'
                              )
                            ) : (
                              'Not applicable'
                            )}
                          </td>
                          <td>
                            {chatRole(agent.role) && (
                              <Button
                                small
                                variant="quiet"
                                aria-label="Chat"
                                title="Open chat"
                                icon={MessageSquare}
                                onClick={() => navigate('chat', agent.key)}
                              >
                                <span className="agents-extra">Chat</span>
                              </Button>
                            )}
                            {fixable ? (
                              <Button
                                small
                                aria-label={'Edit ' + agent.name}
                                onClick={() =>
                                  setEditing({ role, initial: agent, creating: false })
                                }
                              >
                                Edit
                              </Button>
                            ) : (
                              <Button
                                className="agents-extra"
                                small
                                onClick={() => navigate('agents', agent.key)}
                              >
                                Inspect
                              </Button>
                            )}
                          </td>
                        </tr>
                      )
                    })}
                    {open && (
                      <tr className="agents-role-details">
                        <td colSpan={5}>
                          <div>{role.description}</div>
                          <span className="small-text muted">Invoked by {role.caller}</span>
                        </td>
                        <td>{!!visible.length && addButton}</td>
                      </tr>
                    )}
                  </tbody>
                )
              })}
            </table>
          </div>
        )}
        {!!archived.length && (
          <details className="agents-inspector">
            <summary>Archived conversations · {archived.length}</summary>
            <div className="agents-roles">
              {archived.map((key) => (
                <button
                  className="spread"
                  type="button"
                  key={key}
                  onClick={() => navigate('agents', '~archive', key)}
                >
                  <code>{key}</code>
                  <span className="muted small-text">
                    {byAgent.get(key)?.length === 1
                      ? '1 message'
                      : byAgent.get(key)?.length + ' messages'}
                  </span>
                  <ChevronRight aria-hidden size={16} />
                </button>
              ))}
            </div>
          </details>
        )}
      </div>
      {archiveKey && (
        <Drawer
          title="Archived conversation"
          description={archiveKey + ' · Read only'}
          onClose={() => navigate('agents')}
        >
          {history.error && <Notice tone="warning">{history.error}</Notice>}
          <Transcript messages={byAgent.get(archiveKey) ?? []} name={archiveKey} />
        </Drawer>
      )}
      {tree && (
        <ProgramTree
          close={() => setTree(false)}
          select={(role) => {
            setTree(false)
            setFilter('')
            setQuery(role.name)
            setExpanded([role.key])
          }}
        />
      )}
      {picker && (
        <RolePicker
          title="Choose an Agent role"
          roles={roles}
          choose={add}
          onClose={() => setPicker(false)}
        />
      )}
      {removing && <AgentRemoval agent={removing} onClose={() => setRemoving(undefined)} />}
      {selected && manifest && !editing && !removing && (
        <AgentDetails
          agent={selected}
          role={manifest}
          discovery={discovery}
          messages={byAgent.get(selected.key) ?? []}
          historyIssue={history.error || (!history.data ? 'Loading messages…' : undefined)}
          remove={() => setRemoving(selected)}
          edit={() => setEditing({ role: manifest, initial: selected, creating: false })}
        />
      )}
      {editing && (
        <AgentEditor
          {...editing}
          previousThreads={byAgent}
          discovery={discovery}
          onClose={() => setEditing(undefined)}
        />
      )}
    </>
  )
}
