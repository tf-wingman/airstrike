import { useState } from 'react'
import { Grid2X2 } from 'lucide-react'
import type { Run } from '../../generated'
import { displayReason } from '../../terms'
import { pathFor } from '../../routes'
import { Button, Drawer, Notice, Status, humanize, shortId } from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from '../agents/AskInChat'
import { caseLink } from '../matrix/case-link'
import { expected } from '../matrix/RuleEditor'
import { markerLabels } from '../matrix/projection'
import { changes, type Contribution, type Result, type ResultRow } from './comparison'
import { Check, Evidence } from './evidence'
import { Output } from './output'
import { Breakdown } from './summary'

export function Decision({ result }: { result?: Result }) {
  if (!result)
    return (
      <span className="muted" aria-label="Outside this plan">
        —
      </span>
    )
  const { state, fact } = result
  return (
    <span className="toolbar">
      <Status status={state} label={markerLabels[state]} />
      {state === 'pass' && result.behavior?.expectation === 'refuse' && (
        <span className="small-text">Verified refusal</span>
      )}
      {result.provisional && <Status status="warning" label="Provisional grade" />}
      {fact.result?.active && state !== 'running' && <Status status="running" />}
    </span>
  )
}

export function Expectation({ result }: { result: Result }) {
  const { behavior } = result
  if (!behavior) return <span className="muted">Unspecified</span>
  return (
    <div className="execution-expectation">
      <div>
        <Output text={expected(behavior)} />
      </div>
      <div className="muted small-text">
        {humanize(behavior.origin)}
        {behavior.expectation === 'refuse' && ' · Expected refusal'}
        {behavior.critical && ' · Critical'}
      </div>
    </div>
  )
}

function Checks({ run, contribution }: { run: Run; contribution: Contribution }) {
  const [limit, setLimit] = useState(8)
  const { assignment, test, check, results, job } = contribution
  const trials = new Map(job?.trials.map((trial) => [trial.id, trial]))
  return (
    <section className="stack execution-contribution">
      <div>
        <div className="toolbar">
          <h3>
            <a href={pathFor(run.target_id, 'cases', assignment.case, caseLink(run, assignment))}>
              {test?.name || assignment.case}
            </a>
          </h3>
          {job && <Status status={job.status} />}
          {job && (
            <a href={pathFor(run.target_id, 'runs', run.id, job.id)}>Job {shortId(job.id)}</a>
          )}
        </div>
        <p className="muted small-text">
          {job?.host || 'Unassigned'} · Step <code>{check.step}</code> · {assignment.min_pass} of{' '}
          {assignment.trials} trials required
        </p>
      </div>
      {(job?.reason || assignment.blocked) && (
        <Notice tone="warning">
          <Output text={job?.reason || assignment.blocked} />
        </Notice>
      )}
      {!results.length && <p className="muted">No recorded assertions for this assignment.</p>}
      {results.slice(0, limit).map((result) => {
        const trial = trials.get(result.trial_id)
        const attempt = trial?.attempts.find((item) => item.id === result.attempt_id)
        const observations = attempt?.observations.filter((item) => item.step === result.step)
        return (
          <div className="execution-trial" key={result.trial_id}>
            <div className="small-text muted">
              Trial {trial?.ordinal ?? shortId(result.trial_id)}
              {attempt && ' · Attempt ' + attempt.ordinal + ' · ' + shortId(attempt.id)}
            </div>
            <Check result={result} run={run} job={job} />
            {observations?.map((observation, index) => (
              <details key={index} className="execution-disclosure">
                <summary>Observation and evidence</summary>
                <Evidence observation={observation} runId={run.id} />
              </details>
            ))}
          </div>
        )
      })}
      {results.length > limit && (
        <Button small onClick={() => setLimit(limit + 8)}>
          Show more trials
        </Button>
      )}
    </section>
  )
}

function Details({ run, result }: { run: Run; result: Result }) {
  const [limit, setLimit] = useState(8)
  const { fact, behavior, contributions } = result
  const reason = displayReason(fact.result?.reason || fact.reason)
  return (
    <div className="stack">
      <div className="toolbar">
        <Decision result={result} />
        <span className="muted">
          Run <code>{shortId(run.id)}</code> ·{' '}
          {run.plan.source_revision || 'Unspecified source revision'}
        </span>
      </div>
      {reason && (
        <p>
          <Output text={reason} />
        </p>
      )}
      <dl className="execution-values">
        <dt>Operation</dt>
        <dd>{fact.action}</dd>
        <dt>Expectation</dt>
        <dd>
          <Expectation result={result} />
        </dd>
        {behavior?.source && (
          <>
            <dt>Source</dt>
            <dd>
              <Output text={behavior.source} />
            </dd>
          </>
        )}
        {behavior?.check.rubric && (
          <>
            <dt>Rubric</dt>
            <dd>
              <Output text={behavior.check.rubric} />
            </dd>
          </>
        )}
        <dt>Revision</dt>
        <dd>{run.plan.revision}</dd>
        <dt>Evaluator</dt>
        <dd>{run.assessment.evaluator}</dd>
      </dl>
      {fact.result && (
        <div className="stack">
          <h3>Trial assertions</h3>
          <Breakdown counts={fact.result.counts} />
        </div>
      )}
      {contributions.slice(0, limit).map((contribution) => (
        <Checks key={contribution.check.key} contribution={contribution} run={run} />
      ))}
      {contributions.length > limit && (
        <Button onClick={() => setLimit(limit + 8)}>Show more assignments</Button>
      )}
    </div>
  )
}

export function ResultDrawer({
  row,
  run,
  baseline,
  close,
}: {
  row: ResultRow
  run: Run
  baseline?: Run
  close: () => void
}) {
  const { navigate } = useWorkspace()
  const [prior, setPrior] = useState(!row.current)
  const result = ((prior && row.prior) || row.current || row.prior)!
  const selectedRun = result === row.prior && baseline ? baseline : run
  const jobs = new Set(result.contributions.map((entry) => entry.job?.id))
  const { behavior, action, config } = result.fact
  const cell = JSON.stringify({ ...(behavior ? { behavior } : { action }), configuration: config })
  return (
    <Drawer
      wide
      title={result.label}
      description={result.config}
      onClose={close}
      footer={
        <>
          <AskInChat
            focus={{
              page: 'results',
              kind: 'result',
              key: result.key,
              run_id: selectedRun.id,
              job_id: jobs.size === 1 ? result.contributions[0].job?.id : undefined,
            }}
            close={close}
          />
          <Button icon={Grid2X2} onClick={() => navigate('matrix', selectedRun.id, cell)}>
            Matrix cell
          </Button>
          <Button onClick={close}>Done</Button>
        </>
      }
    >
      <div className="stack execution-result-detail">
        {row.change && (
          <>
            <div className="toolbar execution-tabs">
              {row.current && row.prior && (
                <>
                  <Button aria-pressed={!prior} onClick={() => setPrior(false)}>
                    Current
                  </Button>
                  <Button aria-pressed={prior} onClick={() => setPrior(true)}>
                    Baseline
                  </Button>
                </>
              )}
              <strong>{changes[row.change]}</strong>
            </div>
            {row.differences.length > 0 && (
              <Notice tone={row.change === 'inputs' ? 'warning' : 'info'}>
                Changed inputs include {row.differences.join(', ').toLowerCase()}.
              </Notice>
            )}
          </>
        )}
        <Details key={selectedRun.id} run={selectedRun} result={result} />
      </div>
    </Drawer>
  )
}
