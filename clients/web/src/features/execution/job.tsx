import { useState } from 'react'
import { ArrowLeft, FileCode2, ListOrdered, Logs } from 'lucide-react'
import type { Assignment, Attempt, Job, Run, TestCase, Trial } from '../../generated'
import { displayReason } from '../../terms'
import { pathFor } from '../../routes'
import { Button, Empty, Notice, PageHeader, Status, humanize, shortId, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { caseLink } from '../matrix/case-link'
import { configLabel } from '../matrix/projection'
import { Controls, terminal } from './controls'
import { Check, Evidence, RunLogs } from './evidence'
import { Output } from './output'
import { steps } from './steps'
import { Elapsed } from './summary'
import './job.css'

type Selection = { trial: Trial; attempt?: Attempt }

function Execution({
  run,
  job,
  test,
  assignment,
  selected,
}: {
  run: Run
  job: Job
  test?: TestCase
  assignment?: Assignment
  selected: Selection
}) {
  const { attempt, trial } = selected
  const observations = attempt?.observations ?? []
  const checks = run.assessment.checks.filter(
    (check) =>
      check.assignment_key === job.assignment_key &&
      check.trial_id === trial.id &&
      check.attempt_id === (attempt?.id ?? null),
  )
  const assessedAttempt = run.assessment.checks.find(
    (check) =>
      check.assignment_key === job.assignment_key &&
      check.trial_id === trial.id &&
      check.attempt_id,
  )?.attempt_id
  const plan = steps(test, assignment)
  const running = attempt && ['running', 'stopping', 'aborting'].includes(attempt.status)
  const current = running ? plan[observations.length] : undefined
  for (const { step } of observations) {
    if (!plan.some(({ key }) => key === step))
      plan.push({ key: step, name: step, kind: 'unplanned' })
  }
  return (
    <div className="stack">
      <div className="toolbar muted small-text">
        <span title={trial.id}>
          Trial {trial.ordinal} · {shortId(trial.id)}
        </span>
        {attempt ? (
          <>
            <span title={attempt.id}>
              Attempt {attempt.ordinal} · {shortId(attempt.id)}
            </span>
            <Status status={attempt.status} />
            <span>
              {timestamp(attempt.started_at)} · <Elapsed work={attempt} />
            </span>
          </>
        ) : (
          <span>No attempt recorded</span>
        )}
      </div>
      {attempt?.reason && (
        <Notice tone="warning">
          <Output text={attempt.reason} />
        </Notice>
      )}
      {attempt && assessedAttempt && assessedAttempt !== attempt.id && (
        <Notice>
          The assessment uses attempt {shortId(assessedAttempt)}. These observations belong to a
          different attempt.
        </Notice>
      )}
      <h2 className="sr-only">Execution timeline</h2>
      <ol className="execution-timeline">
        {plan.map(({ key, name, kind }, index) => {
          const receipts = observations.filter((observation) => observation.step === key)
          return (
            <li key={key}>
              <div className="execution-step-index" aria-hidden>
                {index + 1}
              </div>
              <div className="stack">
                <div className="toolbar">
                  <h3>{name}</h3>
                  <span className="small-text muted">
                    {humanize(kind)} · <code>{key}</code>
                  </span>
                  {!receipts.length &&
                    (current?.key === key ? (
                      <Status status="running" label="In progress" />
                    ) : (
                      <span className="small-text muted">No observation</span>
                    ))}
                </div>
                {receipts.map((observation, index) => (
                  <Evidence key={index} observation={observation} runId={run.id} />
                ))}
                {checks
                  .filter((check) => check.step === key)
                  .map((check) => (
                    <Check key={check.key} result={check} run={run} job={job} />
                  ))}
              </div>
            </li>
          )
        })}
      </ol>
    </div>
  )
}

export function JobDetail({
  run,
  job,
  stale,
  onUpdate,
}: {
  run: Run
  job: Job
  stale: boolean
  onUpdate: (run: Run) => void
}) {
  const { target, navigate } = useWorkspace()
  const [tab, setTab] = useState<'steps' | 'logs'>('steps')
  const [selection, setSelection] = useState('')
  const assignment = run.plan.assignments.find((item) => item.key === job.assignment_key)
  const test = run.plan.definition.cases.find((item) => item.key === assignment?.case)
  const items = job.trials.flatMap<Selection>((trial) =>
    trial.attempts.length ? trial.attempts.map((attempt) => ({ trial, attempt })) : [{ trial }],
  )
  const pinned = items.find(
    ({ attempt, trial }) => selection === attempt?.id || selection === trial.id,
  )
  const selected = pinned ?? items.findLast(({ attempt }) => attempt) ?? items[0]
  const previous = pathFor(target.id, 'runs', run.id)
  return (
    <>
      <a className="execution-back" href={previous}>
        <ArrowLeft size={14} />
        Run {shortId(run.id)}
      </a>
      <PageHeader
        title={test?.name || assignment?.case || 'Job'}
        description={
          <div className="toolbar">
            <Status status={job.status} />
            <span title={job.id}>
              Job <code>{shortId(job.id)}</code>
            </span>
            {assignment && <span>{configLabel(assignment.config)}</span>}
            <Elapsed work={job} />
          </div>
        }
        actions={<Controls run={run} job={job} stale={stale} onUpdate={onUpdate} />}
      />
      <div className="stack">
        {job.cutoff ? (
          <Notice tone="warning">
            This job reached a permanent cutoff. No more steps can start.
          </Notice>
        ) : (
          job.held && (
            <Notice>This job was paused individually. Resume it separately from the run.</Notice>
          )
        )}
        {job.quarantined && (
          <Notice tone="warning">
            This job has quarantined resources.{' '}
            <a href={pathFor(target.id, 'incidents')}>View incidents</a>
          </Notice>
        )}
        {job.reason && (
          <Notice tone="warning">
            <Output text={job.reason} />
          </Notice>
        )}
        <dl className="execution-details">
          <div>
            <dt>Test Host</dt>
            <dd>{job.host || (terminal(job.status) ? 'Unassigned' : 'Awaiting placement')}</dd>
          </div>
          {job.build_host && (
            <div>
              <dt>Build Host</dt>
              <dd>{job.build_host}</dd>
            </div>
          )}
          <div>
            <dt>Source revision</dt>
            <dd>
              <code>{run.plan.source_revision || 'Unspecified'}</code>
            </dd>
          </div>
          <div>
            <dt>Planned trials</dt>
            <dd>
              {assignment?.trials ?? job.trials.length}
              {assignment &&
                ' · ' +
                  assignment.min_pass +
                  (assignment.min_pass === 1 ? ' required pass' : ' required passes')}
            </dd>
          </div>
          {test && (
            <div>
              <dt>Case definition</dt>
              <dd>
                <a
                  className="row"
                  href={pathFor(target.id, 'cases', test.key, caseLink(run, assignment))}
                >
                  <FileCode2 size={14} />
                  Frozen revision {run.plan.revision}
                </a>
              </dd>
            </div>
          )}
        </dl>
        {assignment && (
          <details className="execution-disclosure">
            <summary>Placement and prerequisites</summary>
            <div className="stack">
              <dl className="execution-values">
                <dt>Eligible Hosts</dt>
                <dd>{assignment.hosts.join(', ') || 'None'}</dd>
                <dt>Eligible builders</dt>
                <dd>{assignment.build_hosts.join(', ') || 'None'}</dd>
                <dt>Claims</dt>
                <dd>
                  {Object.entries(test?.claims ?? {})
                    .map(([k, v]) => k + ' × ' + v)
                    .join(', ') || 'None'}
                </dd>
                <dt>Required jobs</dt>
                <dd className="toolbar">
                  {!assignment.requires.length
                    ? 'None'
                    : assignment.requires.map((key) => {
                        const required = run.jobs.find((item) => item.assignment_key === key)
                        return required ? (
                          <a href={pathFor(target.id, 'runs', run.id, required.id)} key={key}>
                            {shortId(required.id)}
                          </a>
                        ) : (
                          <span key={key}>{key}</span>
                        )
                      })}
                </dd>
              </dl>
              {(assignment.blocked || assignment.reasons.length > 0) && (
                <pre>
                  <Output
                    text={[assignment.blocked, ...assignment.reasons.map(displayReason)]
                      .filter(Boolean)
                      .join('\n')}
                  />
                </pre>
              )}
            </div>
          </details>
        )}
        <div className="toolbar">
          <div role="group" aria-label="Job view" className="row execution-tabs">
            <Button
              icon={ListOrdered}
              aria-pressed={tab === 'steps'}
              onClick={() => setTab('steps')}
            >
              Execution
            </Button>
            <Button
              icon={Logs}
              aria-pressed={tab === 'logs'}
              onClick={() => {
                if (!selected?.attempt) setSelection('')
                setTab('logs')
              }}
            >
              Logs
            </Button>
          </div>
          <select
            aria-label="Trial and attempt"
            value={pinned?.attempt?.id ?? pinned?.trial.id ?? ''}
            onChange={(e) => setSelection(e.target.value)}
          >
            <option value="">{tab === 'steps' ? 'Latest attempt' : 'All job logs'}</option>
            {items.map(({ trial, attempt }) => (
              <option
                key={attempt?.id ?? trial.id}
                value={attempt?.id ?? trial.id}
                disabled={tab === 'logs' && !attempt}
              >
                Trial {trial.ordinal} ·{' '}
                {attempt
                  ? 'Attempt ' + attempt.ordinal + ' · ' + humanize(attempt.status)
                  : 'No attempt'}
              </option>
            ))}
          </select>
          <Button variant="quiet" onClick={() => navigate('results', run.id)}>
            Run results
          </Button>
        </div>
        {tab === 'logs' ? (
          <RunLogs run={run} job={job} attemptId={pinned?.attempt?.id} />
        ) : selected ? (
          <Execution
            key={selected.attempt?.id ?? selected.trial.id}
            run={run}
            job={job}
            test={test}
            assignment={assignment}
            selected={selected}
          />
        ) : (
          <Empty
            title="No trials recorded"
            description="Open the job logs to inspect scheduling and setup."
          />
        )}
      </div>
    </>
  )
}
