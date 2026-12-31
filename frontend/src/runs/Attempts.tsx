import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Download } from 'lucide-react'
import { parseJson } from '../json'
import type { ResolvedCase } from '../suites/records'
import { Status } from './Status'
import { duration } from '../duration'
import type { Attempt, CheckResult, Observation, VariantResult } from './results'
import './attempts.css'

interface CheckProps {
  result: VariantResult
  observe?: (observation: Observation) => Promise<void>
  onDraft?: (key: string, dirty: boolean) => void
  definition?: ResolvedCase
}

interface Props extends CheckProps {
  evidenceUrl: (path: string) => string | undefined
  focus?: string
}

function ManualCheck({ result, attempt, check, observe, onDraft }: CheckProps & { attempt: Attempt; check: CheckResult }) {
  const needsJudgment = ['manual', 'judgment'].includes(check.comparison)
  const [pending, setPending] = useState(false)
  const [saved, setSaved] = useState(false)
  const [edit, setEdit] = useState(0)
  const [error, setError] = useState('')
  const defaultType = typeof check.expected === 'string' || check.expected === undefined ? 'text' : 'json'
  const [type, setType] = useState(defaultType)
  const id = attempt.attempt + '/' + check.check_id

  async function record(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!observe || pending || saved) return
    const form = new FormData(event.currentTarget)
    const action = String(form.get('action')).trim()
    const evidence = String(form.get('evidence')).trim()
    const input = String(form.get('actual'))
    if (!action || !evidence) {
      setError('Enter the action and evidence.')
      return
    }
    let actual: unknown = input
    if (type === 'json') {
      try {
        actual = parseJson(input)
      } catch (error) {
        setError(error instanceof RangeError ? error.message : 'Enter a JSON value or select Text.')
        return
      }
    }
    setPending(true)
    setError('')
    try {
      await observe({
        case_id: result.case_id, revision: result.revision, variant_id: result.variant_id,
        target: result.target, attempt: attempt.attempt, check_id: check.check_id,
        action, actual, evidence, judgment: needsJudgment ? form.get('judgment') === 'yes' : null,
      })
      setSaved(true)
      onDraft?.(id, false)
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not save this observation.')
    } finally {
      setPending(false)
    }
  }

  if (saved) return <p role="status">Observation saved.</p>
  return <details className="run-manual" data-private>
    <summary>Record manual check · {check.manual_by}</summary>
    <form className="stack" onSubmit={record} onChange={() => onDraft?.(id, true)}>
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
              <select value={type} onChange={event => setType(event.target.value)}>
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
          <button className="primary">{pending ? 'Saving…' : 'Save observation'}</button>
          <button type="button" onClick={() => {
            setEdit(edit + 1)
            setType(defaultType)
            setError('')
            onDraft?.(id, false)
          }}>Clear</button>
          <span className="muted">The record includes your identity and time. You cannot replace it.</span>
        </div>
      </fieldset>
    </form>
  </details>
}

function Value({ value, missing }: { value: unknown; missing: string }) {
  return value === undefined ? <span className="muted">{missing}</span> : <code>{JSON.stringify(value, null, 2)}</code>
}

function Check({ check, attempt, ...props }: CheckProps & { check: CheckResult; attempt: Attempt }) {
  const { manual } = check
  const step = props.definition?.steps.find(step => step.id === check.step_id)
  const design = step?.checks?.find(item => item.id === check.check_id)
  return <div className="run-check">
    {design && <div>
      <strong>{step?.action}</strong>
      <p>Observe · {design.observed}</p>
      {check.manual_by && design.evidence && <p>Required evidence · {design.evidence}</p>}
    </div>}
    <div className="run-check-values">
      <div>
        <strong>{check.step_id} / {check.check_id}</strong>
        <div className="muted">{check.cleanup ? 'Cleanup · ' : ''}{check.required ? 'Required' : 'Optional'}</div>
      </div>
      <div>
        <span className="muted">Expected · {check.comparison}</span>
        <Value value={check.expected} missing="No expectation" />
      </div>
      <div>
        <span className="muted">Observed</span>
        <Value value={check.actual} missing="No observation" />
      </div>
      <Status value={check.outcome} />
    </div>
    {check.reason && <p>{check.reason}</p>}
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

export function Attempts({ evidenceUrl, focus, ...props }: Props) {
  const { result } = props
  const selected = useRef<HTMLElement>(null)
  useEffect(() => {
    selected.current?.focus()
  }, [focus])
  const firstFailure = result.attempts.find(attempt => attempt.outcome === 'failed')
  return <div className="run-attempts stack">
    {result.native_id && <p>Native test · <code>{result.native_id}</code></p>}
    {!result.attempts.length && <p>No attempt recorded.</p>}
    {result.attempts.map(attempt => <section key={attempt.attempt} className="run-attempt" tabIndex={-1}
      ref={focus === String(attempt.attempt) ? selected : undefined} aria-label={'Attempt ' + attempt.attempt}>
      <header className="row">
        <h3>Attempt {attempt.attempt}</h3>
        <Status value={attempt.outcome} />
        {firstFailure === attempt && <strong>First failure</strong>}
        {!attempt.started && <span>{!result.native_id && attempt.checks.some(check => check.manual_by && !check.manual)
          ? 'Manual check due' : 'Did not start'}</span>}
        {attempt.duration_ms != null && <span>{duration(attempt.duration_ms)}</span>}
        {attempt.trials > 0 && <span>Trials · {attempt.trials}</span>}
      </header>
      <div className="row">
        {attempt.native_outcome && <span className="row">Native result #{attempt.native_attempt} <Status value={attempt.native_outcome} /></span>}
        {attempt.cleanup && <span className="row">Cleanup <Status value={attempt.cleanup} /></span>}
      </div>
      {attempt.reason && <p>{attempt.reason}</p>}
      {!attempt.checks.length && <p>No individual check evidence.</p>}
      {attempt.checks.map(check => <Check key={check.check_id} check={check} attempt={attempt} {...props} />)}
      {attempt.evidence.length > 0 && <div className="row">
        <strong>Evidence</strong>
        {attempt.evidence.map(path => {
          const url = evidenceUrl(path)
          return url ? <a key={path} href={url} download><Download aria-hidden="true" /> {path}</a>
            : <span key={path}>{path} unavailable</span>
        })}
      </div>}
    </section>)}
  </div>
}
