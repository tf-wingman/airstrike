import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ApiError, api, message, useResource } from '../api'
import type { Context, PageProps, Params } from '../types'
import { CaseFields } from './CaseFields'
import { edit, kindOf, serialize, type Draft } from './draft'
import { Text } from './Fields'
import { ProcedureFields, SuiteFields } from './GroupFields'
import { Diff } from './History'
import type { Asset, Tree } from './records'
import type { AssetFile } from './Sheet'

export const names = { cases: 'case', suites: 'suite', procedures: 'procedure' }

export function locationOf(record: Asset, revision?: string): Params {
  const path: Params = revision ? { revision } : {}
  if ('suite_id' in record) return { ...path, case_id: record.id, suite: record.suite_id }
  if ('interface' in record) return { ...path, procedure: record.id }
  return { ...path, suite: record.id }
}

export function recordContext(record: Asset, revision: string): Context {
  const common = { object_id: record.id || undefined, revision }
  if ('suite_id' in record) return { ...common, case_id: record.id || undefined, suite: record.suite_id || undefined }
  if ('case_ids' in record) return { ...common, suite: record.id || undefined }
  return { ...common, filters: { view: 'procedures' } }
}

interface Props extends Pick<PageProps, 'params' | 'setContext' | 'navigate' | 'refresh'> {
  endpoint: string
  record: Asset
  tree: Tree
}

export function Editor({ endpoint, record, tree, params, setContext, navigate, refresh }: Props) {
  // An external edit can refresh the page while the user's form is open.
  // Keep its original base, the exact fields and unsaved text together.
  const [base] = useState({ tree, record })
  const [draft, setDraft] = useState(() => edit(base.record))
  const [reason, setReason] = useState('')
  const [dirty, setDirty] = useState(false)
  const [focus, setFocus] = useState<Context>({
    variant: params.variant, check_id: params.check_id, focused_field: params.step_id
  })
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const [comparison, setComparison] = useState('')
  const [conflict, setConflict] = useState('')
  const latest = useResource<AssetFile>(conflict ? endpoint + '/assets?' + new URLSearchParams({ path: conflict }) : null)
  const kind = kindOf(draft)
  const name = names[kind]
  const fresh = !base.record.id
  const shared = 'suite_id' in base.record && params.suite !== base.record.suite_id
    ? base.tree.suites.find(s => s.id === params.suite && s.case_ids.includes(base.record.id))?.id
    : undefined
  const active = useRef(false)
  const issue = useRef<HTMLDivElement>(null)
  const sectionNames = ['Identity', 'Intent', 'Scope', 'Method', 'Setup', 'Variants', 'Actions and checks', 'Cleanup', 'Review and save']

  useEffect(() => {
    active.current = true
    return () => { active.current = false }
  }, [])
  useEffect(() => {
    const context = recordContext(base.record, base.tree.revision)
    if (shared) context.suite = shared
    setContext({ ...context, draft: true, dirty, ...focus })
  }, [base, dirty, focus, setContext, shared])
  useEffect(() => {
    if (error) issue.current?.focus()
  }, [error])

  function destination(record: Asset, revision?: string) {
    const next = locationOf(record, revision)
    if ('suite_id' in record) {
      if (shared) next.suite = shared
      if (record.variants?.some(v => v.id === params.variant)) next.variant = params.variant
      const owner = record.steps?.find(s => s.checks?.some(c => c.id === params.check_id))
      if (owner) next.check_id = params.check_id
      if (params.step_id && owner) next.step_id = owner.id
      else if (record.steps?.some(s => s.id === params.step_id)) next.step_id = params.step_id
    }
    return next
  }

  function change(next: Draft) {
    setDraft(next)
    setDirty(true)
    setComparison('')
    if (!conflict) setError('')
  }

  function preview() {
    try {
      setComparison(JSON.stringify(serialize(draft)))
    } catch (e) {
      setError(message(e))
    }
  }

  async function save(event: FormEvent) {
    event.preventDefault()
    if (saving || conflict) return
    const path = kind + '/' + draft.id + '.json'
    setSaving(true)
    setError('')
    try {
      if (fresh && base.tree.files.includes(path)) throw new Error('This ID already exists. Choose another ID.')
      if (!reason.trim()) throw new Error('Enter a reason for this change.')
      const value = serialize(draft)
      const saved = await api.post<{ value: Asset, revision: string }>(endpoint + '/assets', {
        base: base.tree.revision, path, value, reason: reason.trim()
      })
      if (!active.current) return
      setContext({ dirty: false })
      refresh()
      navigate('suites', destination(saved.value, saved.revision))
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) setConflict(path)
      setError(message(e))
    } finally {
      setSaving(false)
    }
  }

  function cancel() {
    if (!fresh) navigate('suites', destination(base.record))
    else if (kind === 'cases' && params.suite) navigate('suites', { suite: params.suite })
    else navigate('suites', { view: kind })
  }

  return <form className="suite-edit" onSubmit={save} onFocus={event => {
    const field = event.target
    if (!field.matches('input[name],select[name],textarea[name]')) return
    const step = field.closest<HTMLElement>('[data-step]')?.dataset.step
    setFocus({
      focused_field: [step, field.closest<HTMLElement>('[data-input]')?.dataset.input, field.getAttribute('name')].filter(Boolean).join(' · '),
      variant: field.closest<HTMLElement>('[data-variant]')?.dataset.variant,
      check_id: field.closest<HTMLElement>('[data-check]')?.dataset.check
    })
  }}>
    <header className="page-header">
      <h1>{fresh ? 'New' : 'Edit'} {name}</h1>
      <button type="button" disabled={saving} onClick={cancel}>Cancel</button>
    </header>
    <div className="suite-trail suite-edit-trail row">
      <div>
        {'suite_id' in draft && (shared || draft.suite_id) && <><code>{shared || draft.suite_id}</code> / </>}
        {!fresh && <><code>{base.record.id}</code> · Revision {base.record.revision} · </>}
        {kind === 'cases' ? 'Draft' : fresh ? 'New' : 'Editing'}
        {dirty && ' · Unsaved changes'}
      </div>
      {kind === 'cases' && <select aria-label="Go to case section" value="" onChange={event => {
        const form = event.currentTarget.form
        const part = event.currentTarget.value
        if (!form || !part) return
        const target = form.querySelector<HTMLElement>('[data-part="' + part + '"]')
        target?.focus()
        target?.scrollIntoView?.({ block: 'start' })
      }}>
        <option value="">Go to…</option>
        {sectionNames.map(section => <option key={section}>{section}</option>)}
      </select>}
    </div>
    <fieldset className="stack" disabled={saving}>
      <p className="muted">* Required</p>
      {tree.head !== base.tree.revision &&
        <p className="notice">The test repository changed. AirStrike will save only if this record still matches your base.</p>}
      <div className="suite-columns">
        <Text label="ID" part="Identity" required readOnly={!fresh} value={draft.id} set={id => change({ ...draft, id })}
          hint={fresh ? 'Use letters, numbers, dots, dashes or underscores. Start with a letter or number.' : 'Stable across revisions.'}/>
        <Text label="Title" required value={draft.title} set={title => change({ ...draft, title })}/>
      </div>
      {'suite_id' in draft ? <CaseFields value={draft} set={change} tree={base.tree} selected={params}/> :
        'case_ids' in draft ? <SuiteFields value={draft} set={change} tree={base.tree}/> :
          <ProcedureFields value={draft} set={change} tree={base.tree} endpoint={endpoint}/>}
      <section className="stack">
        <Text label="Reason for change" part="Review and save" required value={reason} set={text => { setReason(text); setDirty(true) }}/>
        {kind === 'cases' && <p className="muted">Saving a changed case starts a draft. Earlier decisions and results stay with their revisions.</p>}
        {error && <div className="error" role="alert" ref={issue} tabIndex={-1}>
          <strong>Changes remain unsaved.</strong> {error}
        </div>}
        {conflict && <>
          <p>Review the latest saved version before editing again.</p>
          {latest.error && <p role="alert" className="error">{latest.error}</p>}
          {latest.data && <Diff before={JSON.stringify(base.record)} after={latest.data.content}/>}
          <button type="button" onClick={cancel}>Return to latest</button>
        </>}
        {comparison && <Diff before={fresh ? '{}' : JSON.stringify(base.record)} after={comparison}/>}
        <div className="actions">
          <button className="primary" disabled={!dirty || !!conflict} type="submit">
            {saving ? 'Saving…' : kind === 'cases' ? 'Save draft' : 'Save ' + name}
          </button>
          <button type="button" onClick={preview}>Review changes</button>
          <button type="button" onClick={cancel}>Cancel</button>
        </div>
      </section>
    </fieldset>
  </form>
}
