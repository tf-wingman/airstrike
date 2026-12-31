import { Check, ChevronDown, CircleAlert, LoaderCircle, X } from 'lucide-react'
import { JsonLiteral } from '../theme/JsonLiteral'
import type { Context, Navigate, Params, Section } from '../types'
import type { Action, Turn } from './useConversation'
import './exchange.css'

const pages = {plan: 'Plan', suites: 'Suites', runs: 'Runs', projects: 'Products', profile: 'My Profile'}

interface LabelProps {
  context: Context
  page: Section
  product: string
}

/** The summary stays compact. Expand it to see the complete request target. */
export function ContextLabel({context: c, page, product}: LabelProps) {
  const target = c.case_id || c.suite || c.object_id || c.run?.slice(-8)
  const summary = [pages[page], target, c.variant, c.check_id, c.revision?.slice(0, 8)].filter(Boolean)
  const entries = [
    ['Product', product], ['Suite', c.suite], ['Case', c.case_id], ['Variant', c.variant],
    ['Check', c.check_id], ['Run', c.run], ['Selection', c.object_id], ['Field', c.focused_field],
    ['Revision', c.revision], ['State', c.dirty ? 'Unsaved edits' : c.draft ? 'Draft' : undefined],
    ...Object.entries(c.filters ?? {}).map(([name, value]) => ['Filter · ' + name, value]),
  ]
  return <details className="chat-context">
    <summary><span>{summary.join(' · ')}</span><ChevronDown aria-hidden /></summary>
    <dl>
      {entries.map(([name, value]) => value && <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}
    </dl>
  </details>
}

function displayValue(value: unknown) {
  if (value && typeof value === 'object' && '$absent' in value && value.$absent === true
    && Object.keys(value).length === 1) return <i>Absent</i>
  // JSON quotes distinguish a string such as "null" from a literal null.
  return <JsonLiteral>{JSON.stringify(value, null, 2)}</JsonLiteral>
}

function targetLink(turn: Turn, navigate: Navigate) {
  const asset = /^(cases|suites)\/([a-zA-Z0-9_.-]+)\.json$/.exec(turn.path)
  if (!asset || !turn.revision) return
  const [, type, id] = asset
  const params: Params = {revision: turn.revision}
  if (type === 'cases') {
    params.case_id = id
    if (turn.context.suite) params.suite = turn.context.suite
    if (turn.context.variant) params.variant = turn.context.variant
  } else params.suite = id
  return <button className="link" title={turn.revision} onClick={() => navigate('suites', params)}>
    {type === 'cases' ? 'Case' : 'Suite'} {id} · {turn.revision.slice(0, 8)}
  </button>
}

interface ExchangeProps {
  turn: Turn
  product: string
  busy: boolean
  dirty: boolean
  control: (turn: Turn, action: Action) => void
  navigate: Navigate
}

export function Exchange({turn, product, busy, dirty, control, navigate}: ExchangeProps) {
  const {status} = turn
  const decision = status === 'confirmation' || status === 'proposed'
  const conflict = !!turn.context.dirty || dirty
  return <article className="chat-exchange">
    <header>
      <strong>You</strong>
      <ContextLabel context={turn.context} page={turn.page} product={product} />
    </header>
    <p>{turn.message}</p>
    <div className="chat-reply">
      <strong>Coordinator</strong>
      {status === 'pending' && <div className="chat-status" role="status">
        <LoaderCircle className="chat-working" aria-hidden />
        <span>{turn.reply || 'Working on your message…'}</span>
        <button className="small" disabled={busy} onClick={() => control(turn, 'cancel')}>Stop</button>
      </div>}
      {status === 'failed' && <strong className="chat-status"><X aria-hidden />Request failed</strong>}
      {status === 'conflict' && <strong className="chat-status"><CircleAlert aria-hidden />Conflict · change not saved</strong>}
      {status === 'cancelled' && <strong>Cancelled</strong>}
      {decision && <strong>{status === 'confirmation' ? 'Confirmation required' : 'Proposed change'}</strong>}
      {status === 'applied' && <strong className="chat-status"><Check aria-hidden />Draft saved</strong>}
      {status !== 'pending' && turn.reply && <p>{turn.reply}</p>}
      {turn.path && targetLink(turn, navigate)}
      {turn.changes.map(change => <section key={change.field} className="chat-change">
        <strong className="syntax-string">{change.field}</strong>
        <div><span className="syntax-keyword">Before</span>{displayValue(change.before)}</div>
        <div><span className="syntax-keyword">After</span>{displayValue(change.after)}</div>
      </section>)}
      {decision && <>
        {conflict && <p role="status">{turn.context.dirty
          ? 'This request included unsaved edits. Save them and send a new request.'
          : 'Resolve your unsaved edits first.'}</p>}
        <div className="actions">
          <button className="primary small" disabled={busy || conflict}
            onClick={() => control(turn, status === 'confirmation' ? 'confirm' : 'apply')}>
            {status === 'confirmation' ? 'Confirm change' : 'Apply change'}
          </button>
          <button className="small" disabled={busy} onClick={() => control(turn, 'cancel')}>Cancel</button>
        </div>
      </>}
    </div>
  </article>
}
