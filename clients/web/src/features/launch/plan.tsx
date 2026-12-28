import { useMemo, useState, type ReactNode } from 'react'
import { ChevronDown } from 'lucide-react'
import type { Assignment, Plan, Task, TestCase } from '../../generated'
import { Button, Notice, Status, humanize } from '../../ui'
import { activeSteps } from '../execution/steps'
import './plan.css'

function pairs(entries: Record<string, string | number | undefined>) {
  return Object.entries(entries)
    .map(([key, value]) => key + ' = ' + value)
    .join(' · ')
}

function taskRequirement(task: Task) {
  switch (task.kind) {
    case 'agent':
      return `Agent ${task.agent} · ${task.rationale}`
    case 'command':
      return 'Command binding · ' + task.command
    case 'http':
      return `${task.method || 'GET'} ${task.url}`
    case 'browser':
      return 'Browser · ' + task.url
    case 'script':
      return 'Script sandbox'
    case 'echo':
      return 'Echo'
  }
}

type PlanIndex = ReturnType<typeof indexPlan>
export function indexPlan(plan: Plan) {
  const tests = new Map(plan.definition.cases.map((test) => [test.key, test]))
  const roles = new Set<string>()
  const judges = new Map(plan.definition.behaviors.map((item) => [item.key, item.check.judge]))
  let blocked = 0
  let checks = 0
  for (const item of plan.assignments) {
    if (item.blocked) blocked++
    checks += item.checks.length
    const test = tests.get(item.case)
    for (const step of test ? activeSteps(test, item) : []) {
      if (step.task.kind === 'agent') roles.add(step.task.agent)
    }
    for (const check of item.checks) {
      const judge = judges.get(check.behavior)
      if (judge) roles.add(judge)
    }
  }
  const omissions = plan.obligations.filter((item) => item.disposition !== 'selected')
  return { tests, roles, judges, blocked, checks, omissions }
}

function PlanDetails({
  assignment,
  test,
  judges,
}: {
  assignment: Assignment
  test?: TestCase
  judges: PlanIndex['judges']
}) {
  const checks = assignment.checks
  return (
    <dl className="launch-job-details">
      <dt>Test Hosts</dt>
      <dd>{assignment.hosts.join(', ') || 'None eligible'}</dd>
      {assignment.build_hosts.length > 0 && (
        <>
          <dt>Build Hosts</dt>
          <dd>{assignment.build_hosts.join(', ')}</dd>
        </>
      )}
      {assignment.requires.length > 0 && (
        <>
          <dt>Prerequisites</dt>
          <dd>{assignment.requires.join(', ')}</dd>
        </>
      )}
      {test && (
        <>
          {test.fixture && (
            <>
              <dt>Fixture</dt>
              <dd>{test.fixture}</dd>
            </>
          )}
          {Object.keys(test.claims).length > 0 && (
            <>
              <dt>Resources</dt>
              <dd>{pairs(test.claims)}</dd>
            </>
          )}
          {test.exclusive && (
            <>
              <dt>Placement</dt>
              <dd>Exclusive Host</dd>
            </>
          )}
          <dt>Steps</dt>
          <dd>
            {activeSteps(test, assignment).map((step) => (
              <div key={step.key}>
                <code>{step.key}</code> · {taskRequirement(step.task)} · {step.timeout_ms || 30000}{' '}
                ms
              </div>
            ))}
          </dd>
        </>
      )}
      <dt>Trials</dt>
      <dd>
        {assignment.min_pass} of {assignment.trials} must pass
      </dd>
      <dt>Checks</dt>
      <dd>
        {checks.map((check) => (
          <div key={check.key}>
            {check.behavior} · {check.step}
            {judges.get(check.behavior) && ' · Judge ' + judges.get(check.behavior)}
          </div>
        ))}
        {checks.length === 0 && 'No direct checks'}
      </dd>
      {assignment.reasons.length > 0 && (
        <>
          <dt>Placement notes</dt>
          <dd>{assignment.reasons.join(' · ')}</dd>
        </>
      )}
    </dl>
  )
}

function Windowed<T>({
  entries,
  render,
}: {
  entries: T[]
  render: (entry: T, index: number) => ReactNode
}) {
  const [limit, setLimit] = useState(20)
  return (
    <>
      {entries.slice(0, limit).map(render)}
      {entries.length > limit && (
        <Button small onClick={() => setLimit(limit + 40)}>
          Show {Math.min(entries.length - limit, 40)} more
        </Button>
      )}
    </>
  )
}

export function PlanPreview({ plan }: { plan: Plan }) {
  const { tests, roles, judges, blocked, checks, omissions } = useMemo(
    () => indexPlan(plan),
    [plan],
  )
  const count = plan.assignments.length
  return (
    <section className="launch-plan stack" aria-label="Launch plan">
      <div className="spread">
        <h3>Plan preview</h3>
        <span className="muted small-text">
          Revision {plan.revision} · {plan.compiler}
        </span>
      </div>
      <div className="launch-metrics" aria-live="polite">
        {[
          [count, 'Jobs'],
          [checks, 'Checks'],
          [blocked, 'Blocked'],
          [omissions.length, 'Omitted'],
        ].map(([value, label]) => (
          <div key={label}>
            <strong>{value}</strong>
            <span className="muted small-text">{label}</span>
          </div>
        ))}
      </div>
      {plan.truncated && (
        <Notice tone="danger">This plan is incomplete. Narrow the scope before starting.</Notice>
      )}
      {count === 0 && (
        <Notice tone="warning">
          No jobs match this scope. Broaden the filters or add an enabled case.
        </Notice>
      )}
      {count > 0 && count === blocked && (
        <Notice tone="warning">
          All jobs are blocked. Starting will record the blockers without executing the cases.
        </Notice>
      )}
      {plan.warnings.map((warning, i) => (
        <Notice tone="warning" key={i}>
          {warning}
        </Notice>
      ))}
      {roles.size > 0 && (
        <Notice>
          This plan may call {roles.size === 1 ? 'an Agent' : 'Agents'} for test steps or grading.
          Review {Array.from(roles).join(', ')} before starting.
        </Notice>
      )}
      {count > 0 && (
        <div className="launch-jobs">
          <Windowed
            entries={plan.assignments}
            render={(job) => (
              <details key={job.key}>
                <summary>
                  <ChevronDown size={15} aria-hidden />
                  <span>
                    <strong>{tests.get(job.case)?.name || job.case}</strong>
                    {Object.keys(job.config).length > 0 && (
                      <span className="muted small-text">{pairs(job.config)}</span>
                    )}
                    {job.blocked && <span className="launch-reason small-text">{job.blocked}</span>}
                  </span>
                  {job.blocked ? (
                    <Status status="blocked" />
                  ) : (
                    <span className="muted small-text">{job.hosts.join(', ')}</span>
                  )}
                </summary>
                <PlanDetails assignment={job} test={tests.get(job.case)} judges={judges} />
              </details>
            )}
          />
        </div>
      )}
      {omissions.length > 0 && (
        <details className="launch-omissions">
          <summary>Omitted combinations ({omissions.length})</summary>
          <Windowed
            entries={omissions}
            render={(entry) => (
              <div key={entry.key}>
                <strong>{entry.behavior || entry.action}</strong> · {humanize(entry.disposition)}
                <div className="muted">
                  {[pairs(entry.config), entry.reason].filter(Boolean).join(' · ')}
                </div>
              </div>
            )}
          />
        </details>
      )}
      <span className="muted mono small-text" title={plan.digest}>
        Plan {plan.digest.slice(0, 16)}
      </span>
    </section>
  )
}
