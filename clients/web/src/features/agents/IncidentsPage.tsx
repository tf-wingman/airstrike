import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ArrowUpRight, MessagesSquare, RefreshCw, ShieldCheck } from 'lucide-react'
import type { Incident, IncidentCommand, IncidentStatus } from '../../generated'
import {
  Button,
  Drawer,
  Empty,
  Field,
  Notice,
  PageHeader,
  Search,
  Status,
  errorMessage,
  humanize,
  shortId,
  timeAgo,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { Output, displayOutput } from '../execution/output'
import {
  allowedCommands,
  commands,
  ownerOnly,
  proposalInfo,
  requiresNote,
  validateNote,
} from './incidentCommands'
import { editRestriction } from './Revisions'
import { useRead } from './useRead'
import './incidents.css'

const statuses: IncidentStatus[] = [
  'open',
  'investigating',
  'awaiting_approval',
  'approved',
  'resolved',
  'dismissed',
]

function IncidentState({ status }: { status: IncidentStatus }) {
  const tone = {
    open: 'warning',
    investigating: 'running',
    awaiting_approval: 'blocked',
    approved: 'approved',
    resolved: 'resolved',
    dismissed: 'dismissed',
  }
  return <Status status={tone[status]} label={humanize(status)} />
}

function Timeline({ incident }: { incident: Incident }) {
  return (
    <section className="agents-compact">
      <h3>Timeline · {incident.actions.length}</h3>
      {!incident.actions.length && <span className="muted">No actions recorded yet.</span>}
      <ol className="agents-timeline">
        {incident.actions.map((entry, index) => (
          <li key={index}>
            <div className="toolbar small-text muted">
              <strong>{humanize(entry.command)}</strong>
              <span>
                <Output text={entry.actor} />
              </span>
              <time dateTime={entry.created_at}>{timestamp(entry.created_at)}</time>
            </div>
            {entry.note && (
              <div className="agents-incident-text">
                <Output text={entry.note} />
              </div>
            )}
            {(entry.digest || entry.request_id || entry.target_revision > 0) && (
              <details>
                <summary>Receipt</summary>
                <dl className="agents-meta">
                  {entry.target_revision > 0 && (
                    <>
                      <dt>Target revision</dt>
                      <dd>{entry.target_revision}</dd>
                    </>
                  )}
                  {entry.request_id && (
                    <>
                      <dt>Request</dt>
                      <dd>
                        <code>{entry.request_id}</code>
                      </dd>
                    </>
                  )}
                  {entry.digest && (
                    <>
                      <dt>Proposal digest</dt>
                      <dd>
                        <code>{entry.digest}</code>
                      </dd>
                    </>
                  )}
                </dl>
              </details>
            )}
          </li>
        ))}
      </ol>
    </section>
  )
}

interface Decision {
  command: IncidentCommand
  revision: number
  targetRevision: number
}

function Inspector({
  incident,
  unavailable,
  reload,
}: {
  incident: Incident
  unavailable?: string
  reload: () => void
}) {
  const { api, navigate, ask, revision, canWrite, isOwner, stale } = useWorkspace()
  const [decision, setDecision] = useState<Decision>()
  const [note, setNote] = useState('')
  const [release, setRelease] = useState(false)
  const [error, setError] = useState('')
  const [receipt, setReceipt] = useState<Incident>()
  const [busy, setBusy] = useState(false)
  const [now, setNow] = useState(Date.now)
  const pending = useRef<AbortController | null>(null)
  const item = receipt && receipt.revision > incident.revision ? receipt : incident
  const waiting = item.status === 'awaiting_approval'
  const { entry, expires, issue, mismatch } = proposalInfo(item, revision, now)
  const restriction = editRestriction(canWrite, stale) ?? unavailable
  const choices = allowedCommands(item.status)
  const changed =
    !!decision && (decision.revision !== item.revision || decision.targetRevision !== revision)
  const command = decision?.command
  const noteIssue = validateNote(note)
  useEffect(() => () => pending.current?.abort(), [])
  useEffect(() => {
    if (!waiting || !Number.isFinite(expires)) return
    const remaining = expires - Date.now()
    if (remaining <= 0) return setNow(Date.now())
    const timer = window.setTimeout(() => setNow(Date.now()), Math.min(remaining + 50, 2147483647))
    return () => window.clearTimeout(timer)
  }, [expires, waiting])

  function disallowed(action: IncidentCommand) {
    if (restriction) return restriction
    if (ownerOnly(action) && !isOwner) return 'Only a Target owner can perform this action.'
    if (action === 'approve') return issue
    if (action === 'deny' && mismatch) return issue
  }

  function choose(action?: IncidentCommand) {
    setError('')
    setNote('')
    setRelease(false)
    setDecision(
      action ? { command: action, revision: item.revision, targetRevision: revision } : undefined,
    )
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (
      pending.current ||
      changed ||
      !decision ||
      !command ||
      disallowed(command) ||
      !choices.includes(command) ||
      noteIssue
    )
      return
    if (command === 'resolve' && !release) return
    if (requiresNote(command) && !note.trim()) return setError('Enter the required details.')
    if (command === 'approve') {
      const expired = proposalInfo(item, revision, Date.now()).issue
      if (expired) return setError(expired)
    }
    const request = new AbortController()
    pending.current = request
    setBusy(true)
    setError('')
    try {
      const saved = await api.incident(
        item.id,
        { revision: decision.revision, command, note: note.trim() },
        request.signal,
      )
      if (request.signal.aborted) return
      if (saved.id !== item.id || saved.target_id !== item.target_id)
        throw new Error('The receipt did not match this incident.')
      setReceipt(saved)
      choose()
    } catch (cause) {
      if (!request.signal.aborted) setError(errorMessage(cause))
    } finally {
      if (!request.signal.aborted) {
        pending.current = null
        setBusy(false)
        reload()
      }
    }
  }

  return (
    <Drawer
      wide
      title={displayOutput(item.title)}
      description={'Incident ' + shortId(item.id) + ' · Revision ' + item.revision}
      busy={busy}
      onClose={() => navigate('incidents')}
      footer={
        <>
          <Button
            icon={MessagesSquare}
            disabled={busy}
            onClick={() =>
              ask(
                'Incident ' +
                  item.id +
                  ' · revision ' +
                  item.revision +
                  '\n' +
                  item.title +
                  '\n' +
                  item.detail,
              )
            }
          >
            Ask Coordinator
          </Button>
          <Button
            icon={ArrowUpRight}
            disabled={busy}
            onClick={() => navigate('runs', item.run_id, item.job_id ?? undefined)}
          >
            Open {item.job_id ? 'job' : 'run'}
          </Button>
        </>
      }
    >
      <div className="stack agents-inspector">
        <div className="toolbar">
          <IncidentState status={item.status} />
          <span className="small-text muted">Opened {timestamp(item.created_at)}</span>
          <code title={item.run_id}>Run {shortId(item.run_id)}</code>
          {item.job_id && <code title={item.job_id}>Job {shortId(item.job_id)}</code>}
        </div>
        <div className="agents-incident-text">
          <Output text={item.detail} />
        </div>
        {item.status === 'approved' && (
          <Notice>
            Approval records permission only. The action is manual. A Target owner must verify
            recovery before resolving this incident and releasing any quarantine.
          </Notice>
        )}
        {item.proposal && (
          <div className="agents-compact">
            <h3>Manual proposal</h3>
            <pre className="agents-code">
              <Output text={item.proposal} />
            </pre>
            {entry && (
              <dl className="agents-meta">
                <dt>Requested by</dt>
                <dd>
                  <Output text={entry.actor} />
                </dd>
                <dt>Target revision</dt>
                <dd>{entry.target_revision}</dd>
                <dt>Digest</dt>
                <dd>
                  <code>{entry.digest || 'Unavailable'}</code>
                </dd>
                {waiting && Number.isFinite(expires) && (
                  <>
                    <dt>Approval window ends</dt>
                    <dd>{timestamp(new Date(expires).toISOString())}</dd>
                  </>
                )}
              </dl>
            )}
            {waiting && issue && <Notice tone="warning">{issue}</Notice>}
            {waiting && !isOwner && (
              <Notice>A Target owner must approve or deny this proposal.</Notice>
            )}
          </div>
        )}
        {item.resolution && (
          <div className="agents-compact">
            <h3>Resolution</h3>
            <div className="agents-incident-text">
              <Output text={item.resolution} />
            </div>
          </div>
        )}
        <hr />
        {restriction && <Notice tone="warning">{restriction}</Notice>}
        <form className="agents-compact" onSubmit={submit}>
          {!command ? (
            <div className="toolbar">
              {choices.map((action) => (
                <Button
                  small
                  key={action}
                  variant={action === 'approve' ? 'primary' : undefined}
                  disabled={!!disallowed(action)}
                  title={disallowed(action)}
                  onClick={() => choose(action)}
                >
                  {commands[action].label}
                </Button>
              ))}
            </div>
          ) : (
            <>
              <h3>{commands[command].label}</h3>
              <p className="small-text muted">{commands[command].effect}</p>
              <Field
                label={commands[command].field + (requiresNote(command) ? '' : ' (optional)')}
                error={noteIssue}
              >
                <textarea
                  rows={4}
                  value={note}
                  required={requiresNote(command)}
                  readOnly={busy}
                  onChange={(e) => {
                    setNote(e.target.value)
                    setError('')
                  }}
                />
              </Field>
              {command === 'resolve' && (
                <label className="row agents-check">
                  <input
                    type="checkbox"
                    required
                    checked={release}
                    disabled={busy}
                    onChange={(e) => setRelease(e.target.checked)}
                  />
                  I verified recovery and confirm safe release for this job.
                </label>
              )}
              {changed && (
                <Notice tone="warning">
                  This incident or Target changed. Cancel and review the current revision before
                  deciding.
                </Notice>
              )}
              {error && <Notice tone="danger">{error}</Notice>}
              <div className="toolbar">
                <Button onClick={() => choose()} disabled={busy}>
                  Cancel
                </Button>
                <Button
                  type="submit"
                  variant="primary"
                  busy={busy}
                  disabled={
                    changed ||
                    !!noteIssue ||
                    !!disallowed(command) ||
                    (command === 'resolve' && !release)
                  }
                >
                  {commands[command].label}
                </Button>
              </div>
            </>
          )}
        </form>
        <hr />
        <Timeline incident={item} />
      </div>
    </Drawer>
  )
}

export function IncidentsPage() {
  const { target } = useWorkspace()
  return <Incidents key={target.id} />
}

function Incidents() {
  const { api, route, target, navigate, eventTick } = useWorkspace()
  const feed = useRead(target.id, (signal) => api.incidents(signal), eventTick)
  const [filter, setFilter] = useState('')
  const [search, setSearch] = useState('')
  const all = feed.data?.filter((item) => item.target_id === target.id) ?? []
  const selected = all.find((item) => item.id === route.id)
  const waiting = all.filter((item) => item.status === 'awaiting_approval').length
  const active = all.filter(
    (item) => item.status !== 'resolved' && item.status !== 'dismissed',
  ).length
  const shown = all.filter(
    (item) =>
      (!filter || filter === item.status) &&
      [item.title, item.detail, item.id, item.run_id, item.job_id, item.proposal, item.resolution]
        .join(' ')
        .toLowerCase()
        .includes(search.trim().toLowerCase()),
  )
  return (
    <>
      <PageHeader
        title="Incidents"
        description={
          all.length
            ? active + ' active · ' + waiting + ' awaiting approval · ' + all.length + ' total'
            : 'Recovery and verification'
        }
        actions={
          <Button icon={RefreshCw} busy={feed.loading} onClick={feed.reload}>
            Refresh
          </Button>
        }
      />
      <div className="stack">
        {!!all.length && (
          <div className="toolbar">
            <Search value={search} onChange={setSearch} placeholder="Search incidents and runs…" />
            <select
              aria-label="Incident status"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            >
              <option value="">All statuses</option>
              {statuses.map((status) => (
                <option value={status} key={status}>
                  {humanize(status)}
                </option>
              ))}
            </select>
          </div>
        )}
        {feed.error && (
          <Notice tone="warning">
            {feed.error} {feed.data && 'Showing previous records.'}
          </Notice>
        )}
        {feed.data && route.id && !selected && (
          <Notice tone="warning">
            This incident is unavailable.{' '}
            <button type="button" className="agents-inline" onClick={() => navigate('incidents')}>
              Show incidents
            </button>
          </Notice>
        )}
        {feed.loading && !feed.data && <p className="muted">Loading incidents…</p>}
        {feed.data &&
          (shown.length ? (
            <div className="table-wrap">
              <table className="agents-table" aria-label="Incident history">
                <thead>
                  <tr>
                    <th>Incident</th>
                    <th>Status</th>
                    <th className="agents-extra">Run</th>
                    <th className="agents-extra">Actions</th>
                    <th className="agents-extra">Updated</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((item) => (
                    <tr key={item.id}>
                      <th scope="row">
                        <button
                          type="button"
                          className="agents-name"
                          onClick={() => navigate('incidents', item.id)}
                        >
                          <Output text={item.title} />
                        </button>
                        <p className="small-text muted truncate agents-incident-summary">
                          <Output text={item.detail} />
                        </p>
                      </th>
                      <td>
                        <IncidentState status={item.status} />
                      </td>
                      <td className="agents-extra">
                        <button
                          type="button"
                          className="agents-inline mono"
                          title={item.run_id}
                          onClick={() => navigate('runs', item.run_id, item.job_id ?? undefined)}
                        >
                          {shortId(item.run_id)}
                        </button>
                      </td>
                      <td className="agents-extra">{item.actions.length}</td>
                      <td className="muted agents-extra" title={timestamp(item.updated_at)}>
                        {timeAgo(item.updated_at)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <Empty
              icon={ShieldCheck}
              title={all.length ? 'No matching incidents' : 'No incidents recorded'}
              description={
                all.length
                  ? 'Clear the search or change the status filter.'
                  : 'Recovery blockers and approval requests for this Target will appear here.'
              }
            />
          ))}
      </div>
      {selected && (
        <Inspector
          key={selected.id}
          incident={selected}
          unavailable={feed.error}
          reload={feed.reload}
        />
      )}
    </>
  )
}
