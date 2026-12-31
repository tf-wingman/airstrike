import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api, message, useResource } from '../api'
import type { PageProps } from '../types'
import { Expectation } from './CaseSheet'
import { locationOf, recordContext } from './Editor'
import { linkChoices, type Choice, type Link, type LinkReview } from './obligations'
import { isAccepted, linkIssue, type CaseRecord, type Check, type ResolvedCase, type Tree } from './records'
import { Facts } from './Sheet'
import './obligations.css'

interface Props extends Pick<PageProps, 'refresh' | 'navigate' | 'params' | 'setContext'> {
  endpoint: string
  record: CaseRecord
  tree: Tree
}

function toggle(ids: string[], id: string) {
  return ids.includes(id) ? ids.filter(value => value !== id) : [...ids, id]
}

function Obligation({ row, link, checks, resolved, editing, verified, change, open, expanded }: {
  row: Choice, link: Link, checks: Check[], resolved: ResolvedCase[], editing: boolean, verified: boolean,
  change: (next: Link) => void, open: () => void, expanded: boolean
}) {
  const { obligation, previous, unavailable, issue } = row
  const broken = !!issue || !!unavailable.length
  const status = broken ? 'Needs repair' : verified ? 'Verified' : previous ? 'Review required' : 'New'
  const complete = link.check_ids.length > 0 && link.variant_ids.length > 0
  return <details className="suite-obligation" open={expanded}>
    <summary>{[obligation?.event || row.id, obligation?.variant, obligation?.observation, status].filter(Boolean).join(' · ')}</summary>
    <div className="stack" data-obligation={row.id}>
      <div className="row">
        <button type="button" className="link mono" onClick={open}>{row.id}</button>
        {obligation && (obligation.required ? 'Required' : 'Optional')}
      </div>
      {obligation && <Facts rows={[
        ['Actor', obligation.actor], ['Variant', obligation.variant], ['Initial state', obligation.initial_state],
        ['Expected', <strong>{obligation.expected}</strong>], ['Prohibited', obligation.prohibited]
      ]}/>}
      {issue && <p className="notice">{issue}</p>}
      {previous && <div className="stack">
        <p>{verified ? 'Saved' : 'Previous'} · Variants <code>{previous.variant_ids.join(', ')}</code>
          {' · '}Checks <code>{previous.check_ids.join(', ')}</code></p>
        {unavailable.length > 0 && <p className="notice">Unavailable or ineligible · {unavailable.join(', ')}.
          {editing && !issue && ' Select replacements below.'}</p>}
        {editing && !verified && !broken &&
          <button type="button" className="small" onClick={() => change(previous)}>Use these IDs</button>}
      </div>}
      {editing && !issue && <div className="suite-columns">
        <fieldset className="suite-pick"><legend>{obligation?.required ? 'Required variants' : 'Variants'}</legend>
          {row.variants.map(v => <label className="row" key={v.id}>
            <input type="checkbox" name="Variant" checked={link.variant_ids.includes(v.id)}
              onChange={() => change({ ...link, variant_ids: toggle(link.variant_ids, v.id) })}/>
            <code>{v.id}</code>{v.required === false && 'Optional'}
          </label>)}
        </fieldset>
        <fieldset className="suite-pick"><legend>Required behavior checks</legend>
          {checks.map(c => <label className="row" key={c.id}>
            <input type="checkbox" name="Check" checked={link.check_ids.includes(c.id)}
              onChange={() => change({ ...link, check_ids: toggle(link.check_ids, c.id) })}/>
            <code>{c.id}</code>{c.observed}
          </label>)}
        </fieldset>
      </div>}
      {complete && <div className="table-wrap"><table aria-label={'Selected expectations for ' + row.id}>
        <thead><tr><th>Variant</th><th>Check</th><th>Case expectation</th></tr></thead>
        <tbody>{resolved.filter(v => link.variant_ids.includes(v.variant.id)).flatMap(v =>
          v.steps.flatMap(s => (s.checks ?? []).filter(c => link.check_ids.includes(c.id)).map(c =>
            <tr key={JSON.stringify([v.variant.id, c.id])}>
              <th scope="row"><code>{v.variant.id}</code></th><td>{c.id}</td>
              <td><Expectation check={c}/></td>
            </tr>)))}</tbody>
      </table></div>}
    </div>
  </details>
}

export function ObligationLinks({ endpoint, record: source, tree: latest, navigate, params, refresh, setContext }: Props) {
  const [{ record, tree }] = useState({ record: source, tree: latest })
  const query = new URLSearchParams({ case_id: record.id, revision: tree.revision })
  const info = useResource<LinkReview>(endpoint + '/links?' + query)
  const cases = useResource<ResolvedCase[]>(record.variants?.length ? endpoint + '/resolve?' + query : null)
  const [draft, setDraft] = useState<Link[]>()
  const [reason, setReason] = useState('')
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const [field, setField] = useState('')
  const [saved, setSaved] = useState<LinkReview>()
  const here = useRef<HTMLDivElement>(null)
  const current = tree.head === tree.revision
  const review = saved ?? info.data
  const planIssue = review?.verified && linkIssue(record, tree)
  const base = locationOf(record, tree.revision)
  if (params.suite && tree.suites.some(s => s.id === params.suite && s.case_ids.includes(record.id))) base.suite = params.suite
  for (const key of ['variant', 'step_id', 'check_id']) if (params[key]) base[key] = params[key]
  const dirty = !!draft || !!reason
  const accepted = isAccepted(record, tree)
  useEffect(() => {
    setContext({ ...recordContext(record, tree.revision), suite: base.suite, dirty, draft: !accepted,
      focused_field: field, filters: { view: 'obligations' } })
  }, [record, tree.revision, accepted, base.suite, dirty, field, setContext])

  const { rows, checks, removed } = review ? linkChoices(record, review) : { rows: [], checks: [], removed: [] }
  const links = draft ?? rows.map(row => row.initial)
  const editing = current && !!review && (!review.verified || !!draft)
  const missing = links.filter(l => !l.variant_ids.length || !l.check_ids.length).length
  const uncovered = record.variants?.filter(v => !links.some(l => l.variant_ids.includes(v.id))) ?? []
  const failure = checks.some(c => c.id === record.failure_check)
  const ready = editing && !!cases.data && !saving && !missing && !uncovered.length && failure &&
    rows.length > 0 && !rows.some(row => row.issue)

  async function confirm(event: FormEvent) {
    event.preventDefault()
    if (!ready) return
    setSaving(true)
    setError('')
    try {
      const result = await api.post<LinkReview>(endpoint + '/links', {
        base: tree.revision, case_id: record.id, revision: record.revision, links, reason: reason.trim()
      })
      if (!here.current) return
      if (!result.verified) throw new Error(result.reason || 'The links need further review.')
      setContext({ dirty: false })
      setDraft(undefined)
      setReason('')
      setSaved(result)
      refresh()
      if (result.revision !== tree.revision) navigate('suites', { ...params, revision: result.revision })
    } catch (error) {
      setError(message(error))
    } finally {
      setSaving(false)
    }
  }

  return <div ref={here}>
    <div className="suite-trail row">
      <button className="link" onClick={() => navigate('suites', base)}>Back to case</button>
      <code>{base.suite} / {record.id}</code> · Revision {record.revision} · {accepted ? 'Accepted' : 'Draft'}{dirty && ' · Unsaved changes'}
    </div>
    <header className="page-header">
      <div><h1>Obligation links</h1><p className="muted">{record.title}</p></div>
      <div className="actions">
        <button onClick={() => navigate('plan', { view: 'scope', revision: tree.revision })}>Open scope</button>
        {current && <button onClick={() => navigate('suites', { ...base, action: 'edit' })}>Edit case</button>}
      </div>
    </header>
    <form className="stack" onSubmit={confirm} onFocus={event => {
      const id = event.target.closest<HTMLElement>('[data-obligation]')?.dataset.obligation
      setField([id, event.target.getAttribute('name')].filter(Boolean).join(' · '))
    }}>
      <p>Each obligation states a behavior to verify. Confirm the variants and checks that test it. This saves the links only. Acceptance and run evidence stay separate.</p>
      {current && latest.head !== tree.revision && <p className="notice">The repository changed. Your selection still uses the earlier snapshot.</p>}
      {!record.obligation_ids?.length && <p className="notice">Choose a selected obligation in Scope. Add its ID under Intent in the case editor.</p>}
      {(info.loading || cases.loading) && <p role="status">Loading links…</p>}
      {info.error && <p role="alert" className="error">{info.error} <button type="button" onClick={info.reload}>Retry links</button></p>}
      {cases.error && <p role="alert" className="error">{cases.error} <button type="button" onClick={cases.reload}>Retry checks</button></p>}
      {review && <>
        <div className="row">
          <strong>{review.verified ? 'Verified links' : 'Unverified links'} · {rows.length}</strong>
          {current && !editing && <button type="button" className="small" onClick={() => setDraft(links)}>Edit links</button>}
        </div>
        {review.reason && <p className="notice">{review.reason}</p>}
        {planIssue && <p className="notice"><strong>Plan conflict</strong> · {planIssue}{' '}
          <button type="button" className="link" onClick={() => navigate('plan', { view: 'scope', revision: tree.revision })}>
            Review the affected cases
          </button>
        </p>}
        {removed.map(link => <p className="notice" key={link.obligation_id}>
          Removed obligation · {link.obligation_id}. Variants {link.variant_ids.join(', ')} · Checks {link.check_ids.join(', ')}.
          {' '}Restore the ID in the case editor to link it again.</p>)}
        <fieldset className="stack" disabled={saving}>
          {rows.map((row, i) => <Obligation key={row.id} row={row} checks={checks} link={links[i]}
            resolved={cases.data ?? []} editing={editing} verified={review.verified}
            expanded={rows.length === 1 || !!row.issue || !!row.unavailable.length}
            change={next => { setDraft(current => (current ?? links).with(i, next)); setError('') }}
            open={() => navigate('plan', { view: 'scope', object_id: row.id, revision: tree.revision })}/>)}
          {editing && rows.length > 0 && <>
            {!failure && <p className="notice">Set the failure check to a required behavior check in the case editor.</p>}
            {missing > 0 && <p role="status">{missing} {missing === 1 ? 'obligation needs' : 'obligations need'} at least one variant and one check.</p>}
            {uncovered.length > 0 && <p>Unlinked variants · {uncovered.map(v => v.id).join(', ')}</p>}
            {uncovered.some(v => v.required === false) && review.selected.every(o => o.required) &&
              <p className="notice">Optional variants need an optional obligation. Review the case and scope before linking.</p>}
            <label className="field">Reason (optional)
              <input name="Reason" value={reason} onChange={event => setReason(event.target.value)}/>
            </label>
            {error && <p role="alert" className="error">Links remain unsaved. {error}</p>}
            <div className="actions">
              <button disabled={!ready} type="submit" className="primary">{saving ? 'Saving…' : 'Confirm links'}</button>
              <button type="button" onClick={() => navigate('suites', base)}>Cancel</button>
              {error && <button type="button" onClick={() => navigate('suites', locationOf(record))}>Open latest case</button>}
            </div>
          </>}
        </fieldset>
      </>}
    </form>
  </div>
}
