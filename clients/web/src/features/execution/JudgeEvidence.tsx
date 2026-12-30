import { Fragment, useState } from 'react'
import { Logs } from 'lucide-react'
import type { Observation, Run } from '../../generated'
import { displayReason } from '../../terms'
import { Button, Status } from '../../ui'
import { type JudgeCheck } from './calibration'
import { Evidence, RunLogs } from './evidence'
import { Output } from './output'

// Keep the same inputs as the Judge sample. A false or zero value is real data.
function Reply({ observation }: { observation: Observation }) {
  const { stdout, data } = observation
  const present =
    data !== null &&
    (typeof data === 'string'
      ? !!data.trim()
      : typeof data !== 'object' || Object.keys(data).length > 0)
  if (!stdout.trim() && !present)
    return <p className="muted">No reply or structured data was recorded.</p>
  return (
    <>
      {stdout.trim() && (
        <>
          <h3>Observed reply</h3>
          <div className="calibration-sample" tabIndex={0}>
            <Output text={stdout} />
          </div>
        </>
      )}
      {present && (
        <>
          <h3>Observed data</h3>
          <pre className="calibration-sample" tabIndex={0}>
            <Output text={JSON.stringify(data, null, 2)} />
          </pre>
        </>
      )}
    </>
  )
}

export function JudgeEvidence({
  run,
  check,
  rubric,
}: {
  run: Run
  check: JudgeCheck
  rubric: string
}) {
  const [logs, setLogs] = useState(false)
  const job = run.jobs.find((item) => item.assignment_key === check.assignment_key)
  const trial = job?.trials.find((item) => item.id === check.trial_id)
  const attempt = trial?.attempts.find((item) => item.id === check.attempt_id)
  const observations = attempt?.observations.filter((item) => item.step === check.step) ?? []
  const grades = observations.flatMap((item) =>
    item.grades.filter((entry) => entry.behavior === check.behavior),
  )
  return (
    <div className="execution-trial">
      {!observations.length && <p className="muted">No observation available for this attempt.</p>}
      {observations.map((item, index) => (
        <Reply key={index} observation={item} />
      ))}
      <h3>Rubric</h3>
      <p className="calibration-rubric">
        <Output text={rubric || 'Unavailable'} />
      </p>
      <details className="execution-disclosure">
        <summary>Judge decision and citations</summary>
        <div className="execution-trial">
          <div className="toolbar">
            <Status status={check.verdict} />
            <Status status="warning" label="Provisional" />
          </div>
          {grades.length ? (
            grades.map((grade, index) => (
              <div key={index} className="execution-grade">
                <span className="muted">
                  {grade.agent} · {grade.model} {grade.effort}
                </span>
                <p>
                  <Output text={grade.reason} />
                </p>
                {grade.citations.length > 0 && (
                  <pre>
                    <Output text={grade.citations.join('\n')} />
                  </pre>
                )}
              </div>
            ))
          ) : (
            <p>
              <Output text={displayReason(check.reason)} />
            </p>
          )}
        </div>
      </details>
      <details className="execution-disclosure">
        <summary>Observation and evidence</summary>
        <div className="execution-trial">
          <dl className="execution-values">
            {Object.entries({
              Run: run.id,
              Step: check.step,
              Check: check.key,
              Trial: check.trial_id,
              Attempt: check.attempt_id,
              Assessment: run.assessment.digest,
            }).map(([label, value]) => (
              <Fragment key={label}>
                <dt>{label}</dt>
                <dd>
                  <code>{value}</code>
                </dd>
              </Fragment>
            ))}
          </dl>
          {observations.map((item, index) => (
            <Evidence key={index} observation={item} runId={run.id} technicalOnly />
          ))}
          {job && (
            <div>
              <Button icon={Logs} small aria-expanded={logs} onClick={() => setLogs(!logs)}>
                {logs ? 'Hide step logs' : 'Step logs'}
              </Button>
              {logs && (
                <RunLogs run={run} job={job} attemptId={check.attempt_id} step={check.step} />
              )}
            </div>
          )}
        </div>
      </details>
    </div>
  )
}
