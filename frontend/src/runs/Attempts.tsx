import { useState, type FormEvent } from 'react'
import { Download } from 'lucide-react'
import { Status } from './Status'
import type { Attempt, CheckResult, Observation, VariantResult } from './results'
import './attempts.css'

interface Props {
  result: VariantResult
  evidenceUrl: (path: string) => string
  observe?: (observation: Observation) => Promise<void>
}

function ManualCheck({ result, attempt, check, observe }: Required<Omit<Props, 'evidenceUrl'>> & {
  attempt: Attempt
  check: CheckResult
}) {
  const needsJudgment = ['manual', 'judgment'].includes(check.comparison)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const [type, setType] = useState(typeof check.expected === 'string' || check.expected === undefined ? 'text' : 'json')

  async function record(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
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
        actual = JSON.parse(input)
      } catch {
        setError('Enter a JSON value or select Text.')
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
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Could not save this observation.')
    } finally {
      setPending(false)
    }
  }

  return <details className="run-manual">
    <summary>Record manual check · {check.manual_by}</summary>
    <form className="stack" onSubmit={record}>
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
      {error && <p className="error" role="alert">{error}</p>}
      <div className="actions">
        <button className="primary" disabled={pending}>{pending ? 'Saving…' : 'Save observation'}</button>
        <span className="muted">The record includes your identity and time. You cannot replace it.</span>
      </div>
    </form>
  </details>
}

function Value({ value, missing }: { value: unknown; missing: string }) {
  return value === undefined ? <span className="muted">{missing}</span> : <code>{JSON.stringify(value, null, 2)}</code>
}

function Check({ check, attempt, result, observe }: Omit<Props, 'evidenceUrl'> & { check: CheckResult; attempt: Attempt }) {
  const { manual } = check
  return <div className="run-check">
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
    </div> : check.manual_by && observe
      ? <ManualCheck check={check} attempt={attempt} result={result} observe={observe} />
      : check.manual_by && <p>Manual check assigned to {check.manual_by}</p>}
  </div>
}

export function Attempts({ result, evidenceUrl, observe }: Props) {
  const firstFailure = result.attempts.find(attempt => attempt.outcome === 'failed')
  return <div className="run-attempts stack">
    {result.native_id && <p>Native test · <code>{result.native_id}</code></p>}
    {!result.attempts.length && <p>No attempt recorded.</p>}
    {result.attempts.map(attempt => <section key={attempt.attempt} className="run-attempt">
      <header className="row">
        <h3>Attempt {attempt.attempt}</h3>
        <Status value={attempt.outcome} />
        {firstFailure === attempt && <strong>First failure</strong>}
        {!attempt.started && <span>Did not start</span>}
        {attempt.duration_ms != null && <span>{attempt.duration_ms} ms</span>}
        {attempt.trials > 0 && <span>Trials · {attempt.trials}</span>}
      </header>
      <div className="row">
        {attempt.native_outcome && <>Native result #{attempt.native_attempt} <Status value={attempt.native_outcome} /></>}
        {attempt.cleanup && <>Cleanup <Status value={attempt.cleanup} /></>}
      </div>
      {attempt.reason && <p>{attempt.reason}</p>}
      {!attempt.checks.length && <p>No individual check evidence.</p>}
      {attempt.checks.map(check => <Check key={check.check_id} check={check} attempt={attempt} result={result} observe={observe} />)}
      {attempt.evidence.length > 0 && <div className="row">
        <strong>Evidence</strong>
        {attempt.evidence.map(path => <a key={path} href={evidenceUrl(path)} download>
          <Download aria-hidden="true" /> {path}
        </a>)}
      </div>}
    </section>)}
  </div>
}
