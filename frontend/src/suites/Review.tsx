import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ChevronRight, Edit3, History as HistoryIcon } from 'lucide-react'
import { api, message } from '../api'
import type { PageProps, Params } from '../types'
import { CaseLinks } from './CaseLinks'
import { CaseSheet, type Selection } from './CaseSheet'
import { ReviewState, SuiteSheet, type BrowseProps } from './Directory'
import { kindOf } from './draft'
import { locationOf, names, recordContext } from './Editor'
import { History } from './History'
import { ProcedureSheet } from './ProcedureSheet'
import type { Asset, CaseRecord, Tree } from './records'
import { isAccepted, linkIssue } from './records'

interface Props extends BrowseProps, Pick<PageProps, 'refresh' | 'refreshKey'> {
  endpoint: string
  record: Asset
}

export function EarlierSnapshot({ tree, navigate, location }: Pick<BrowseProps, 'tree' | 'navigate'> & { location: Params }) {
  if (tree.head === tree.revision) return null
  const { revision: _revision, case_revision: _number, action: _action, ...latest } = location
  return <p className="notice suite-review-panel">
    Earlier test snapshot <code title={tree.revision}>{tree.revision.slice(0, 10)}</code>.{' '}
    <button className="link" onClick={() => navigate('suites', latest)}>Open latest</button>
  </p>
}

function Acceptance({ endpoint, tree, record, refresh }: {
  endpoint: string, tree: Tree, record: CaseRecord, refresh: () => void
}) {
  const [open, setOpen] = useState(false)
  const [pending, setPending] = useState(false)
  const [done, setDone] = useState(false)
  const [error, setError] = useState('')
  const trigger = useRef<HTMLButtonElement>(null)
  const reason = useRef<HTMLInputElement>(null)
  const issues = tree.diagnostics[record.id] ?? []

  useEffect(() => {
    if (open) reason.current?.focus()
  }, [open])

  function close() {
    if (pending) return
    setOpen(false)
    setError('')
    trigger.current?.focus()
  }

  async function accept(event: FormEvent) {
    event.preventDefault()
    if (issues.length || pending || done) return
    setPending(true)
    setError('')
    try {
      await api.post(endpoint + '/acceptance', {
        base: tree.revision, case_id: record.id, revision: record.revision, reason: reason.current?.value.trim() ?? ''
      })
      setOpen(false)
      setDone(true)
      refresh()
    } catch (error) {
      setError(message(error))
    } finally {
      setPending(false)
    }
  }

  if (issues.length) return <details className="notice suite-review-panel">
    <summary>Cannot accept this design · {issues.length} unresolved {issues.length === 1 ? 'item' : 'items'}</summary>
    <ul>{issues.map((issue, index) => <li key={index}><code>{issue.path}</code> · {issue.message}</li>)}</ul>
  </details>

  return <div className="suite-review-panel">
    {done ? <p role="status">Revision {record.revision} accepted.</p> :
      <button className="primary" type="button" ref={trigger} aria-expanded={open} onClick={() => open ? close() : setOpen(true)}>
        Accept revision {record.revision}
      </button>}
    {open && <form onSubmit={accept} className="notice stack" onKeyDown={e => {
      if (e.key === 'Escape') { e.preventDefault(); close() }
    }}>
      <h3>Accept {record.id} · Revision {record.revision}</h3>
      <p>Matching evidence can support a release review. This decision applies only to this design and its pinned references. It does not run a test.</p>
      <label className="field">Reason (optional)<input ref={reason} disabled={pending}/></label>
      {error && <p role="alert" className="error">{error}</p>}
      <div className="actions">
        <button type="submit" className="primary" disabled={pending}>{pending ? 'Accepting…' : 'Confirm acceptance'}</button>
        <button type="button" disabled={pending} onClick={close}>Cancel</button>
      </div>
    </form>}
  </div>
}

export function Review({ endpoint, record, tree, params, navigate, setContext, refresh, refreshKey }: Props) {
  const kind = kindOf(record)
  const family = 'suite_id' in record ? record : undefined
  const group = family && tree.suites.find(s => s.id === params.suite &&
    (family.suite_id === s.id || s.case_ids.includes(family.id)))
  const suite = group?.id || family?.suite_id
  const accepted = !!family && isAccepted(family, tree)
  const journeyId = 'interface' in record
    ? Object.entries(tree.journey_sources ?? {}).find(([, id]) => id === record.id)?.[0]
    : undefined
  const journey = journeyId ? tree.journeys?.find(item => item.id === journeyId) : undefined
  const journeyIssues = journeyId ? tree.diagnostics[journeyId] ?? [] : []
  const executable = family ?? journey
  const [tab, setTab] = useState<'sheet' | 'links' | 'history'>('sheet')
  const [search, setSearch] = useState('')
  const [selected, select] = useState<Selection>({
    variant: params.variant || family?.variants?.[0]?.id || '', check_id: params.check_id, step_id: params.step_id, filters: {}
  })
  const runVariant = journey?.variants?.[0]?.id ?? selected.variant
  const current = tree.head === tree.revision
  const issue = family && linkIssue(family, tree)
  const details: Params = locationOf(record, tree.revision)
  if (suite) details.suite = suite
  if (selected.variant) details.variant = selected.variant
  if (selected.check_id) details.check_id = selected.check_id
  if (selected.step_id) details.step_id = selected.step_id

  useEffect(() => {
    const context = recordContext(record, tree.revision)
    if ('case_ids' in record) context.filters = { view: 'suites', search }
    if (family) Object.assign(context, {
      suite, variant: selected.variant || undefined, check_id: selected.check_id, draft: !accepted,
      focused_field: selected.step_id, filters: selected.filters
    })
    setContext(context)
  }, [accepted, family, record, search, selected, setContext, suite, tree.revision])

  return <>
    <EarlierSnapshot tree={tree} navigate={navigate} location={details}/>
    <nav className="row suite-trail" aria-label="Current test record">
      <button className="link" onClick={() => navigate('suites', {
        view: kind === 'procedures' ? 'procedures' : 'suites', revision: tree.revision
      })}>{kind === 'procedures' ? 'Procedures' : 'Suites'}</button>
      {suite && <><ChevronRight/><button className="link" onClick={() =>
        navigate('suites', { suite, revision: tree.revision })}>{suite}</button></>}
      <ChevronRight/><code>{record.id}</code><span>· Revision {record.revision}</span>
      {family && <ReviewState accepted={accepted}/>}
    </nav>
    <header className="page-header">
      <h1>{record.title}</h1>
      {current && <div className="actions">
        <button onClick={() => navigate('suites', { ...details, action: 'edit' })}><Edit3/>Edit {names[kind]}</button>
        {executable && runVariant && executable.variants?.some(v => v.id === runVariant) &&
          <button onClick={() => navigate('runs', {
            action: 'new', case_id: executable.id, variant: runVariant, revision: tree.revision
          })}>Set up run</button>}
      </div>}
    </header>
    <nav className="tabs" aria-label="Record views">
      <button aria-current={tab === 'sheet' ? 'page' : undefined} onClick={() => setTab('sheet')}>
        {family ? 'Review sheet' : kind === 'suites' ? 'Suite' : 'Procedure'}
      </button>
      {family && <button onClick={() => navigate('suites', { ...details, action: 'links' })}>Obligation links</button>}
      {executable && <button aria-current={tab === 'links' ? 'page' : undefined} onClick={() => setTab('links')}>Implementation and runs</button>}
      <button aria-current={tab === 'history' ? 'page' : undefined} onClick={() => setTab('history')}><HistoryIcon/>History</button>
    </nav>
    <div hidden={tab !== 'sheet'}>
      {journeyIssues.length > 0 && <div className="notice suite-review-panel">
        <strong>Review the procedure before execution.</strong>
        {journeyIssues.map((problem, i) => <p key={i}>{problem.message}</p>)}
      </div>}
      {issue && <p className="notice suite-review-panel">{issue}{' '}
        <button className="link" onClick={() => navigate('suites', { ...details, action: 'links' })}>Review links</button>
      </p>}
      {family && !accepted && <Acceptance {...{ record: family, endpoint, tree, refresh }}/>}
      {family && <CaseSheet {...{ record: family, tree, endpoint, selected, select, navigate }}/>}
      {'case_ids' in record && <SuiteSheet {...{ suite: record, tree, navigate, search, setSearch }}/>}
      {'interface' in record && <ProcedureSheet {...{ record, endpoint, revision: tree.revision, navigate }}/>}
    </div>
    {tab === 'links' && executable && <CaseLinks {...{ record: executable, tree, endpoint, navigate, refreshKey }}/>}
    {tab === 'history' && <History endpoint={endpoint} path={kind + '/' + record.id + '.json'} revision={tree.revision}
      references={family ? [
        'suites/' + family.suite_id + '.json',
        ...Object.keys(family.fixtures ?? {}).map(id => 'fixtures/' + id + '.json'),
        ...Object.keys(family.rules ?? {}).map(id => 'fixtures/rules/' + id + '.json')
      ] : []}
      open={revision => navigate('suites', { ...details, revision })}/>}
  </>
}
