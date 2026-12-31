import { useEffect, useRef, useState } from 'react'
import { ArrowLeft, ChevronDown, ChevronRight, FileSearch, Pause, Play, RefreshCw, RotateCcw, Square } from 'lucide-react'
import { api, message, useResource } from '../api'
import { pageOf, pageRows, Paging } from '../Paging'
import type { ResolvedCase } from '../suites/records'
import type { PageProps } from '../types'
import { Attempts } from './Attempts'
import { EvidenceReview } from './EvidenceReview'
import { Reports } from './Reports'
import { Issues, SelectionInfo, Timestamp, useRefresh } from './Overview'
import { Status } from './Status'
import { count, isProcedure, projectPath, purposes } from './campaign'
import { duration } from '../duration'
import { active, fileUrl, needsRecovery, requiredGaps, type Counts, type Run } from './run'
import type { Observation, Outcome } from './results'
import './detail.css'

const outcomes: Outcome[] = ['failed', 'blocked', 'incomplete', 'unverified', 'skipped', 'passed']

function caseTitle(run: Run, id: string) {
  return run.case_titles && Object.hasOwn(run.case_titles, id) ? run.case_titles[id] : ''
}

function Coverage({ counts }: { counts: Counts }) {
  return <section className="run-coverage">
    <h2>Saved report · {requiredGaps(counts)}</h2>
    <p>{count(counts.selected, 'target assignment')} · {count(counts.attempts, 'attempt')} · {count(counts.trials, 'generated trial')}</p>
    <div className="row">{outcomes.map(outcome => <span className="row" key={outcome}>
      <Status value={outcome} />{counts[outcome]}
    </span>)}</div>
    <details>
      <summary>Coverage and counts</summary>
      <p>Native tests · {counts.discovered} discovered · {counts.collected} collected</p>
      <p>Of {counts.selected} assignments · {counts.started} started · {counts.checked} checked · {counts.completed} complete</p>
      <p>Each assignment pairs a variant with a target. Retries add attempts to that assignment.</p>
    </details>
  </section>
}

function Progress({ run }: { run: Run }) {
  const { progress } = run
  if (!progress) return <p role="status">Waiting for worker progress.</p>
  const { total, completed, blocked, active, cleanup, event } = progress
  const location = event && [event.case_id, event.variant_id].filter(Boolean).join(' ')
  return <section className="run-progress">
    <h2>{completed} of {total} assignments · {blocked} blocked</h2>
    {total > 0 && <progress aria-label="Completed assignments" value={completed} max={total} />}
    {active.length === 1 && <p>Active · {active[0]}</p>}
    {active.length > 1 && <details>
      <summary>{active.length} active commands</summary>
      <ul>{active.map((label, index) => <li key={index}>{label}</li>)}</ul>
    </details>}
    {!!cleanup.length && <div className="error"><Issues title="Cleanup" items={cleanup} inline /></div>}
    {event && <p className="muted">{[`${event.source} #${event.sequence}`, location, event.event].filter(Boolean).join(' · ')}</p>}
    {run.status === 'paused' && <p>New work is paused. Active runners can finish and clean up.</p>}
  </section>
}

function Controls({ run, path, refresh, dirty }: { run: Run; path: string; refresh: () => void; dirty: boolean }) {
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const finished = !active(run) && !needsRecovery(run) && run.result
  async function control(action: 'stop' | 'pause' | 'resume' | 'retry' | 'recover' | 'reparse') {
    if (action === 'stop' && !window.confirm('Stop this run? Pending work will be canceled. Required cleanup will continue.')) return
    setPending(true)
    setError('')
    try {
      await api.post(path + '/control', { action, generation: run.generation })
    } catch (reason) {
      setError(message(reason))
    } finally {
      refresh()
      setPending(false)
    }
  }

  return <div>
    <fieldset className="actions" aria-label="Run controls" disabled={pending || dirty}>
      {run.status === 'running' && <button onClick={() => control('pause')}><Pause aria-hidden="true" />Pause</button>}
      {run.status === 'paused' && <button onClick={() => control('resume')}><Play aria-hidden="true" />Resume</button>}
      {active(run) && run.status !== 'stopping' && <button className="danger" onClick={() => control('stop')}><Square aria-hidden="true" />Stop</button>}
      {needsRecovery(run) && <button onClick={() => control('recover')}><RefreshCw aria-hidden="true" />Recover</button>}
      {finished && run.reparse_revision && <button onClick={() => control('reparse')}
        title="Create a new report from recorded evidence. No tests will run.">
        <FileSearch aria-hidden="true" />Reparse saved evidence
      </button>}
      {finished && run.retry_candidate &&
        <button onClick={() => control('retry')}><RotateCcw aria-hidden="true" />Retry eligible work</button>}
    </fieldset>
    {error && <p role="alert" className="error">{error}</p>}
  </div>
}

export function Detail({ product, navigate, refreshKey, params, setContext }: PageProps) {
  const path = projectPath(product.id) + '/runs/' + encodeURIComponent(params.run)
  const { data: run, loading, reload, replace, error } = useResource<Run>(path, refreshKey)
  const [search, setSearch] = useState('')
  const [status, setStatus] = useState('')
  const [target, setTarget] = useState('')
  const [page, setPage] = useState(0)
  const assignments = useRef<HTMLHeadingElement>(null)
  const [drafts, setDrafts] = useState<string[]>([])
  const dirty = drafts.length > 0
  const procedure = !!params.case_id && isProcedure(params.case_id)
  const source = procedure ? run?.journey_sources?.[params.case_id] : undefined
  const query = new URLSearchParams({ case_id: params.case_id, variant: params.variant, revision: run?.test_revision || '' })
  const design = useResource<ResolvedCase>(params.case_id && params.variant && run?.test_revision
    ? projectPath(product.id) + '/resolve?' + query : null)
  useEffect(() => setDrafts([]), [params.case_id, params.variant, params.target])
  useRefresh(reload, !loading && run && active(run) ? 2000 : null)
  useEffect(() => {
    setContext({ run: params.run, revision: run?.test_revision, case_id: procedure ? undefined : params.case_id,
      variant: params.variant, object_id: source || params.target, dirty, check_id: drafts.at(-1)?.split('/')[1],
      filters: { search, status, target, attempt: drafts.at(-1)?.split('/')[0] || params.attempt || '',
        assignment_case: params.case_id || '', assignment_target: params.target || '' } })
  }, [setContext, params.run, params.case_id, params.variant, params.target, params.attempt, run?.test_revision, search, status, target, drafts, dirty, source, procedure])

  if (!run) return error ? <div className="page"><p className="error" role="alert">{error}</p>
    <button onClick={reload}>Refresh</button> <button onClick={() => navigate('runs')}>History</button></div>
    : <div className="page" role="status">Loading run…</div>

  const { result, selection } = run
  const outdated = run.reparse_revision && run.reparse_revision !== run.parser_revision
  const queryText = search.toLowerCase().trim()
  const selected = params.case_id && result?.results.find(row => row.case_id === params.case_id &&
    row.variant_id === params.variant && row.target === (params.target ?? ''))
  const executions = result?.results.filter(row => {
    // Saving one check can change the outcome or reason. Keep other drafts mounted.
    if (dirty && row === selected) return true
    return (!target || row.target === target) &&
      (!status || row.outcome === status || (status === 'manual' && row.attempts.some(attempt =>
        attempt.checks.some(check => check.manual_by && !check.manual)))) &&
      (!queryText || [caseTitle(run, row.case_id), row.case_id, run.journey_sources?.[row.case_id], row.variant_id,
        row.native_id, row.reason].join(' ').toLowerCase().includes(queryText))
  }) ?? []
  // A link from Suites can request an attempt on any page and target.
  const linked = selected ? executions.indexOf(selected) : -1
  const range = pageRows(executions, linked < 0 ? page : pageOf(linked))

  function changePage(next: number) {
    if (params.case_id) navigate('runs', { run: params.run })
    setPage(next)
  }

  const observe = !active(run) && !needsRecovery(run) ? async (entry: Observation | Observation[]) => {
    const payload = Array.isArray(entry) ? { observations: entry } : entry
    const saved = await api.post<Run>(path + '/observe', { ...payload, generation: run.generation })
    if (saved?.id === run.id && saved.generation > run.generation) replace(saved)
    else reload()
  } : undefined

  return <div className="page run-detail">
    <button className="link" onClick={() => navigate('runs')}><ArrowLeft aria-hidden="true" />Run history</button>
    <header className="page-header">
      <div>
        <h1 title={run.id}>{purposes[selection.purpose]} · {run.id.slice(-8)}</h1>
        <div className="row"><Status value={run.status} /> · {run.trigger} · <Timestamp value={run.created_at} /></div>
      </div>
      <Controls run={run} path={path} refresh={reload} dirty={dirty} />
    </header>
    <div className="stack">
      {error && <p role="alert" className="error">{error} <button className="link" onClick={reload}>Refresh</button></p>}
      {run.error && <p role="alert" className="error">{run.error}</p>}
      {active(run) && <Progress run={run} />}
      {active(run) && run.counts && <p className="notice">The results below are from the previous report. Work is still in progress.</p>}
      {run.counts && <Coverage counts={run.counts} />}
      <div className="run-builds">
        <p><strong>Targets</strong> · {run.targets?.map(item => item.id + ' (' + item.build + ')').join(', ') || selection.targets.join(', ')}</p>
        <p><strong>Source</strong> · <code title={run.source_revision}>{run.source_revision?.slice(0, 12) || 'Unavailable'}</code>
          {' · '}<strong>Tests</strong> · <code title={run.test_revision}>{run.test_revision?.slice(0, 12)}</code></p>
        <SelectionInfo selection={selection} sources={run.journey_sources} />
        {selection.selected.some(item => isProcedure(item.case_id)) &&
          <p className="muted">Procedure results apply only to the linked steps. Full source cases need separate evidence.</p>}
        {result && <p>Elapsed · {duration(result.elapsed_ms)} · Total runner time · {duration(result.runner_ms)}</p>}
        {run.parser_revision && <p>Latest report parser · <code>{run.parser_revision}</code></p>}
      </div>
      {run.files.length > 0 && <Reports key={run.generation} run={run} path={path} />}
      {run.status === 'completed' && outdated &&
        <p className="notice">The parser has changed. Reparse saved evidence before release review. No tests will run.</p>}
      {!outdated && run.counts && result && run.status === 'completed' && run.generation > 0 &&
        <EvidenceReview key={path + '/' + run.generation} run={run} path={path} />}
      {!!run.unavailable?.length && <div className="error"><Issues title="Unavailable evidence" items={run.unavailable} inline /></div>}
      {!!result?.issues.length && <div className="notice"><Issues title="Run issues" items={result.issues} /></div>}
      {!!result?.unknown.length && <div className="notice"><Issues title="Unmatched results" items={result.unknown} inline /></div>}
      {result && <>
        <h2 ref={assignments}>Assignments · {executions.length} of {result.results.length}</h2>
        {dirty && <p role="status">Unsaved manual observations. Save them before filtering or retrying.</p>}
        <fieldset className="run-filters" disabled={dirty} onChange={() => changePage(0)}>
          <input type="search" aria-label="Search results" placeholder="Title, ID, variant or reason" value={search} onChange={event => setSearch(event.target.value)} />
          <select aria-label="Outcome" value={status} onChange={event => setStatus(event.target.value)}>
            <option value="">All outcomes</option>
            {outcomes.map(value => <option key={value} value={value}>{value.charAt(0).toUpperCase() + value.slice(1)}</option>)}
            <option value="manual">Manual checks due</option>
          </select>
          <select aria-label="Target" value={target} onChange={event => setTarget(event.target.value)}>
            <option value="">All targets</option>
            {selection.targets.map(id => <option key={id}>{id}</option>)}
          </select>
          <Paging label="assignments" page={range} onChange={next => {
            changePage(next)
            assignments.current?.scrollIntoView?.({ block: 'start' })
          }} />
        </fieldset>
        {!executions.length && <p>No assignments match this selection.</p>}
        <div>
          {range.rows.map(row => {
            const { target, case_id, variant_id: variant } = row
            const open = executions[linked] === row
            const firstFailure = row.attempts.find(attempt => attempt.outcome === 'failed')
            const journey = isProcedure(case_id)
            const origin = journey ? run.journey_sources?.[case_id] : undefined
            const title = caseTitle(run, case_id)
            return <section key={JSON.stringify([case_id, variant, target])} className="run-assignment">
              <button className="ghost" aria-expanded={open}
                onClick={() => {
                  setPage(range.index)
                  navigate('runs', open ? { run: run.id } : { run: run.id, case_id, variant, target })
                }}>
                {open ? <ChevronDown aria-hidden="true" /> : <ChevronRight aria-hidden="true" />}
                <span>
                  <strong>{journey && 'Procedure · '}{title || origin || case_id}</strong>
                  {title ? <small className="muted">{origin || case_id}{!journey && ' / ' + variant}</small> :
                    !journey && ' / ' + variant}
                </span>
                <span>{target || 'No matching target'}</span>
                <span>{count(row.attempts.length, 'attempt')}{firstFailure && row.attempts.length > 1 && ' · First failure #' + firstFailure.attempt}</span>
                <Status value={row.outcome} />
              </button>
              {open && <div className="stack">
                <div className="row">
                  {row.revision > 0 && (!journey || origin) ? <button className="link"
                    onClick={() => navigate('suites', origin ? { procedure: origin, revision: run.test_revision } :
                      { case_id, variant, revision: run.test_revision })}>
                    Open {journey ? 'procedure' : 'case'} revision {row.revision}
                  </button> : <span>{journey ? 'Procedure' : 'Case'} revision unavailable</span>}
                  {row.profile_id && <span>Profile · {row.profile_id}</span>}
                </div>
                {row.reason && <p>{row.reason}</p>}
                {design.error && <p className="error">Case description unavailable. {design.error}</p>}
                <Attempts result={row} focus={params.attempt} observe={observe}
                  definition={design.data?.revision === row.revision ? design.data : undefined}
                  evidenceUrl={file => run.unavailable?.includes(file) ? undefined : fileUrl(path, file)}
                  onDraft={(id, dirty) => setDrafts(previous => dirty && previous.at(-1) === id ? previous : [
                    ...previous.filter(key => key !== id), ...(dirty ? [id] : []),
                  ])} />
              </div>}
            </section>
          })}
        </div>
      </>}
    </div>
  </div>
}
