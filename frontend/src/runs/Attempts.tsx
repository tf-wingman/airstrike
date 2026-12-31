import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { Download } from 'lucide-react'
import { parseJson } from '../json'
import { JsonLiteral } from '../theme/JsonLiteral'
import type { ResolvedCase } from '../suites/records'
import { Status } from './Status'
import { duration } from '../duration'
import type { Attempt, CheckResult, Observation, VariantResult } from './results'
import './attempts.css'

interface Props {
  result: VariantResult
  observe?: (observation: Observation | Observation[]) => Promise<void>
  onDraft?: (key: string, dirty: boolean) => void
  definition?: ResolvedCase
  evidenceUrl: (path: string) => string | undefined
  focus?: string
}

type ReadDraft = () => Observation | undefined

interface CheckProps extends Pick<Props, 'result' | 'definition' | 'evidenceUrl'> {
  attempt: Attempt
  check: CheckResult
  observe?: (observation: Observation) => Promise<void>
  onDraft: (key: string, read?: ReadDraft) => void
  batch: boolean
}

function ManualCheck({ result, attempt, check, observe, onDraft, batch }: CheckProps) {
  const needsJudgment = ['manual', 'judgment'].includes(check.comparison)
  const [pending, setPending] = useState(false)
  const [saved, setSaved] = useState(false)
  const [edit, setEdit] = useState(0)
  const [error, setError] = useState('')
  const defaultType = typeof check.expected === 'string' || check.expected === undefined ? 'text' : 'json'
  const id = attempt.attempt + '/' + check.check_id

  function read(fields: HTMLFormElement): Observation | undefined {
    const invalid = (reason: string) => {
      const details = fields.closest('details')
      if (details) details.open = true
      setError(reason)
      fields.scrollIntoView?.({ block: 'center' })
      fields.reportValidity()
    }
    if (!fields.checkValidity()) {
      invalid('Complete this observation before saving.')
      return
    }
    const form = new FormData(fields)
    const action = String(form.get('action')).trim()
    const evidence = String(form.get('evidence')).trim()
    const input = String(form.get('actual'))
    if (!action || !evidence) {
      invalid('Enter the action and evidence.')
      return
    }
    let actual: unknown = input
    if (form.get('type') === 'json') {
      try {
        actual = parseJson(input)
      } catch (error) {
        invalid(error instanceof RangeError ? error.message : 'Enter a JSON value or select Text.')
        return
      }
    }
    return {
      case_id: result.case_id, revision: result.revision, variant_id: result.variant_id,
      target: result.target, attempt: attempt.attempt, check_id: check.check_id,
      action, actual, evidence, judgment: needsJudgment ? form.get('judgment') === 'yes' : null,
    }
  }

  async function record(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!observe || pending || saved) return
    const observation = read(event.currentTarget)
    if (!observation) return
    setPending(true)
    setError('')
    try {
      await observe(observation)
      setSaved(true)
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not save this observation.')
    } finally {
      setPending(false)
    }
  }

  if (saved) return <p role="status">Observation saved.</p>
  return <details className="run-manual" data-private>
    <summary>Record manual check · {check.manual_by}</summary>
    <form className="stack" onSubmit={record} onChange={event => {
      const form = event.currentTarget
      setError('')
      onDraft(id, () => read(form))
    }}>
      <fieldset className="stack" disabled={pending}>
        <div className="stack" key={edit}>
          <label className="field">Action performed
            <input required name="action" />
          </label>
          <div className="run-observation">
            <label className="field">Actual observation
              <textarea required name="actual" rows={2} />
            </label>
            <label className="field">Value type
              <select name="type" defaultValue={defaultType}>
                <option value="text">Text</option>
                <option value="json">JSON</option>
              </select>
            </label>
          </div>
          <label className="field">Evidence or reference
            <input required name="evidence" />
          </label>
          {needsJudgment && <label className="field">Does the observation match the expectation?
            <select name="judgment" required defaultValue="">
              <option value="" disabled>Select a judgment</option>
              <option value="yes">Yes</option>
              <option value="no">No</option>
            </select>
          </label>}
        </div>
        {error && <p className="error" role="alert">{error}</p>}
        <div className="actions">
          <button className={batch ? undefined : 'primary'}>{pending ? 'Saving…' : 'Save observation'}</button>
          <button type="button" onClick={() => {
            setEdit(edit + 1)
            setError('')
            onDraft(id)
          }}>Clear</button>
          <span className="muted">The record includes your identity and time. You cannot replace it.</span>
        </div>
      </fieldset>
    </form>
  </details>
}

function Value({ value, missing }: { value: unknown; missing: string }) {
  return value === undefined ? <span className="muted">{missing}</span> : <JsonLiteral>{JSON.stringify(value, null, 2)}</JsonLiteral>
}

function belongsToCheck(raw: string, { result, attempt, check }: CheckProps) {
  try {
    const event = JSON.parse(raw)
    const nativeAttempt = event.attempt === undefined ? 1 : event.attempt
    return event.native_id === result.native_id && nativeAttempt === attempt.native_attempt &&
      event.step_id === check.step_id && event.check_id === check.check_id
  } catch {
    return false
  }
}

function EventLines({ url, lines, ...props }: CheckProps & { url: string; lines: number[] }) {
  const [records, setRecords] = useState<(string | undefined)[] | null>()
  useEffect(() => {
    const controller = new AbortController()
    const { signal } = controller
    fetch(url, { signal, redirect: 'error' })
      .then(response => {
        if (!response.ok) throw new Error()
        return response.text()
      })
      .then(text => {
        if (signal.aborted) return
        // Keep blank lines in the parser's numbering and render the original digits and escapes.
        const rows = text.split(/\r?\n/)
        setRecords(lines.map(line => rows[line - 1]))
      })
      .catch(() => { if (!signal.aborted) setRecords(null) })
    return () => controller.abort()
  }, [url, lines])

  if (records === null) return <p className="error" role="alert">Could not load the saved event file.</p>
  if (!records) return <p role="status">Loading evidence…</p>
  return <section className="run-check-events panel" data-private tabIndex={0} aria-label={'Evidence for ' + props.check.check_id}>
    {records.map((raw, index) => raw && belongsToCheck(raw, props)
      ? <div key={index}><span className="muted">Line {lines[index]}</span><pre>{raw}</pre></div>
      : <p key={index} role="alert">Line {lines[index]} unavailable for this check.</p>)}
  </section>
}

function CheckEvidence(props: CheckProps) {
  const [open, setOpen] = useState(false)
  const { check, attempt, evidenceUrl } = props
  const lines = check.event_lines
  if (!lines?.length || lines.some(line => !Number.isSafeInteger(line) || line < 1)) {
    return <p className="muted">No event line linked to this check.</p>
  }
  const files = attempt.evidence.filter(path => /^invocation-[1-9]\d*\/events\.jsonl$/.test(path))
  const url = files.length === 1 && evidenceUrl(files[0])
  if (!url) return <p className="muted">Event file unavailable for this check.</p>
  return <>
    <div className="row">
      <button className="link" type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? 'Hide' : 'View'} evidence · {files[0]} · {lines.length === 1 ? 'line ' + lines[0] : lines.length + ' lines'}
        <span className="sr-only"> for {check.check_id}, attempt {attempt.attempt}</span>
      </button>
    </div>
    {open && <EventLines key={url + '#' + lines} url={url} lines={lines} {...props} />}
  </>
}

function Check({ check, attempt, ...props }: CheckProps) {
  const { manual } = check
  const step = props.definition?.steps.find(step => step.id === check.step_id)
  const design = step?.checks?.find(item => item.id === check.check_id)
  return <div className="run-check">
    {design && <div>
      <strong>{step?.action}</strong>
      {check.manual_by && step && <div className="row">
        {step.actor && <span>Actor · {step.actor}</span>}
        {step.control && <span>Control · {step.control}</span>}
        {step.after && <span>Wait for · {step.after}</span>}
        {!!step.timeout_ms && <span>Timeout · {step.timeout_ms} ms</span>}
      </div>}
      <p>Observe · {design.observed}</p>
      {check.manual_by && design.evidence && <p>Required evidence · {design.evidence}</p>}
    </div>}
    <div className="run-check-values">
      <div>
        <strong className="syntax-string">{check.step_id} / {check.check_id}</strong>
        <div className="muted">{check.cleanup ? 'Cleanup · ' : ''}{check.required ? 'Required' : 'Optional'}</div>
      </div>
      <div>
        <span className="muted syntax-keyword">Expected · {check.comparison}</span>
        <Value value={check.expected} missing="No expectation" />
      </div>
      <div>
        <span className="muted syntax-keyword">Observed</span>
        <Value value={check.actual} missing="No observation" />
      </div>
      <Status value={check.outcome} />
    </div>
    {check.reason && <p>{check.reason}</p>}
    {!manual && !check.manual_by && <CheckEvidence check={check} attempt={attempt} {...props} />}
    {manual ? <div className="notice">
      <strong>{manual.observer}</strong> · <time dateTime={manual.time}>{manual.time}</time>
      <p>{manual.action}</p>
      <p>Evidence · {manual.evidence}</p>
      {manual.judgment != null && <p>Judgment · {manual.judgment ? 'Matches' : 'Does not match'}</p>}
    </div> : check.manual_by && props.observe
      ? <ManualCheck check={check} attempt={attempt} {...props} />
      : check.manual_by && <p>Manual check assigned to {check.manual_by}</p>}
  </div>
}

function startLabel(nativeId: string, attempt: Attempt) {
  if (nativeId && !attempt.native_outcome) return 'Start unknown'
  if (!nativeId && attempt.checks.some(check => check.manual_by && !check.manual)) return 'Manual check due'
  return 'Did not start'
}

export function Attempts({ evidenceUrl, focus, observe, onDraft, ...props }: Props) {
  const { result } = props
  const drafts = useRef(new Map<string, ReadDraft>())
  const [count, setCount] = useState(0)
  const [saving, setSaving] = useState<'one' | 'batch' | null>(null)
  const [error, setError] = useState('')
  const selected = useRef<HTMLElement>(null)
  // Focus a linked attempt before the browser paints the new page of results.
  useLayoutEffect(() => {
    selected.current?.focus()
  }, [focus])

  // Read only touched forms, at submit time. Closing a form retains its draft.
  function edit(key: string, read?: ReadDraft) {
    if (read) drafts.current.set(key, read)
    else drafts.current.delete(key)
    setError('')
    setCount(drafts.current.size)
    onDraft?.(key, !!read)
  }

  const save = observe && (async (entry: Observation | Observation[]) => {
    setSaving(Array.isArray(entry) ? 'batch' : 'one')
    setError('')
    try {
      await observe(entry)
      for (const item of Array.isArray(entry) ? entry : [entry]) edit(item.attempt + '/' + item.check_id)
    } finally {
      setSaving(null)
    }
  })

  async function saveTogether() {
    if (!save || saving) return
    const observations: Observation[] = []
    for (const read of drafts.current.values()) {
      const item = read()
      if (!item) return
      observations.push(item)
    }
    try {
      await save(observations)
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not save these observations.')
    }
  }

  const firstFailure = result.attempts.find(attempt => attempt.outcome === 'failed')
  return <fieldset className="run-attempts stack" aria-label="Test attempts" disabled={!!saving}>
    {result.native_id && <p>Native test · <code>{result.native_id}</code></p>}
    {!result.attempts.length && <p>No attempt recorded.</p>}
    {result.attempts.map(attempt => <section key={attempt.attempt} className="run-attempt" tabIndex={-1}
      ref={focus === String(attempt.attempt) ? selected : undefined} aria-label={'Attempt ' + attempt.attempt}>
      <header className="row">
        <h3>Attempt {attempt.attempt}</h3>
        <Status value={attempt.outcome} />
        {firstFailure === attempt && <strong>First failure</strong>}
        {!attempt.started && <span>{startLabel(result.native_id, attempt)}</span>}
        {attempt.duration_ms != null && <span>{duration(attempt.duration_ms)}</span>}
        {attempt.trials > 0 && <span>Trials · {attempt.trials}</span>}
      </header>
      <div className="row">
        {attempt.native_outcome && <span className="row">Native result #{attempt.native_attempt} <Status value={attempt.native_outcome} /></span>}
        {attempt.cleanup && <span className="row">Cleanup <Status value={attempt.cleanup} /></span>}
      </div>
      {attempt.reason && <p>{attempt.reason}</p>}
      {!attempt.started && result.native_id && attempt.checks.some(check => check.manual_by) &&
        <p className="muted">Manual evidence applies only to the observed checks. It cannot mark this native attempt as passed.</p>}
      {!attempt.checks.length && <p>No individual check evidence.</p>}
      {attempt.checks.map(check => <Check key={check.check_id} check={check} attempt={attempt}
        evidenceUrl={evidenceUrl} observe={save} onDraft={edit} batch={count > 1} {...props} />)}
      {attempt.evidence.length > 0 && <div className="row">
        <strong>Evidence</strong>
        {attempt.evidence.map(path => {
          const url = evidenceUrl(path)
          return url ? <a key={path} href={url} download><Download aria-hidden="true" /> {path}</a>
            : <span key={path}>{path} unavailable</span>
        })}
      </div>}
    </section>)}
    {save && count > 1 && <div className="run-save-observations">
      {error && <p role="alert" className="error">{error}</p>}
      <div className="actions">
        <button className="primary" onClick={saveTogether}>
          {saving === 'batch' ? 'Saving…' : `Save ${count} observations together`}
        </button>
        <span className="muted">All edited checks in this assignment. Saved observations are final.</span>
      </div>
    </div>}
  </fieldset>
}
