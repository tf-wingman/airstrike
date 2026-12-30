import { useMemo, useState, type ReactNode } from 'react'
import { ChevronDown } from 'lucide-react'
import type { Assignment, Plan, Task, TestCase } from '../../generated'
import { displayReason } from '../../terms'
import { Button, Notice, Status, humanize } from '../../ui'
import { activeSteps } from '../execution/steps'
import { sliceRange } from '../execution/summary'
import { commandFor, matchesFilters } from '../matrix/case-link'
import { disabledCaseLookup } from '../matrix/disabled'
import { rowKey } from '../matrix/sheet'
import { count } from '../resources/shared'
import { effectivePolicy } from './scope'
import './plan.css'

function pairs(entries: Record<string, string | number | undefined>) {
  return Object.entries(entries)
    .map(([key, value]) => key + ' = ' + value)
    .join(' · ')
}

function taskRequirement(task: Task, config: Assignment['config']) {
  switch (task.kind) {
    case 'agent':
      return `Agent ${task.agent} · ${task.rationale}`
    case 'command':
      return 'Command binding · ' + task.command
    case 'command_map': {
      const command = commandFor(task.routes, config)
      return command ? 'Command binding · ' + command : 'No unique command route'
    }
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
  const matrix = plan.definition.matrices?.find((m) => m.key === plan.scope.matrix)
  const rows = new Set<string>()
  const roles = new Set<string>()
  const judges = new Map(plan.definition.behaviors.map((item) => [item.key, item.check.judge]))
  let blocked = 0
  let checks = 0
  for (const item of plan.assignments) {
    const row = matrix && rowKey(matrix.dimensions, item.config)
    if (row !== undefined) rows.add(row)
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
  const hasDisabledCase = disabledCaseLookup(plan.definition, plan.scope.host)
  const missing: Plan['obligations'] = []
  const disabled: Plan['obligations'] = []
  const other: Plan['obligations'] = []
  const outside: Plan['obligations'] = []
  for (const entry of plan.obligations) {
    if (entry.disposition === 'selected') continue
    // Full previews retain requirements from other rows for coverage reports.
    // Keep them inspectable without counting them as gaps in this selection.
    if (
      matrix &&
      (!matchesFilters(plan.scope.when, entry.config) ||
        (plan.scope.host && entry.config.host && plan.scope.host !== entry.config.host))
    )
      outside.push(entry)
    else if (hasDisabledCase(entry)) disabled.push(entry)
    else if (entry.disposition === 'missing') missing.push(entry)
    else other.push(entry)
  }
  const omissions = [
    { label: 'No matching case', entries: missing },
    { label: 'Matching case disabled', entries: disabled },
    { label: disabled.length || missing.length ? 'Other omissions' : 'Omitted', entries: other },
  ].filter(({ entries }) => entries.length)
  return {
    tests,
    roles,
    judges,
    blocked,
    checks,
    omissions,
    outside,
    plannedRows: matrix && rows.size,
  }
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
                <code>{step.key}</code> · {taskRequirement(step.task, assignment.config)} ·{' '}
                {step.timeout_ms || 30000} ms
              </div>
            ))}
          </dd>
        </>
      )}
      <dt>Trials</dt>
      <dd>
        {assignment.min_pass} of {assignment.trials} must pass
      </dd>
      <dt>Assertions</dt>
      <dd>
        {checks.map((check) => (
          <div key={check.key}>
            {check.behavior} · {check.step}
            {judges.get(check.behavior) && ' · Judge ' + judges.get(check.behavior)}
          </div>
        ))}
        {checks.length === 0 && 'No direct assertions'}
      </dd>
      {assignment.reasons.length > 0 && (
        <>
          <dt>Placement notes</dt>
          <dd>{assignment.reasons.map(displayReason).join(' · ')}</dd>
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

export function PlanPreview({ plan, onPreviewSlice }: { plan: Plan; onPreviewSlice?: () => void }) {
  const { tests, roles, judges, blocked, checks, omissions, outside, plannedRows } = useMemo(
    () => indexPlan(plan),
    [plan],
  )
  const jobs = plan.assignments.length
  const groups = outside.length
    ? [...omissions, { label: 'Outside row filters', entries: outside }]
    : omissions
  const slice = plan.scope.slice
  const range = plan.configuration_range
  const pairwise = effectivePolicy(plan.scope, plan.definition) === 'pairwise'
  // Only replace the planner's exact range notice. Other warnings remain verbatim.
  const rangeNotice =
    slice && range
      ? `Configuration slice ${slice.number} of ${range.slices} covers rows ${range.first}–${range.last} of ${range.total} before exclusions. Counts apply to this slice only.`
      : undefined
  return (
    <section className="launch-plan stack" aria-label="Launch plan">
      <div className="spread">
        <h3>Plan preview</h3>
        <span className="muted small-text">
          {plannedRows !== undefined && count(plannedRows, 'planned row') + ' · '}
          Revision {plan.revision} · {plan.compiler}
        </span>
      </div>
      {slice && range && (
        <Notice>
          <strong>{sliceRange(plan)}</strong>
          <div>Counts apply to this slice only. Other slices require separate runs.</div>
        </Notice>
      )}
      <div className="launch-metrics" aria-live="polite">
        {[
          [jobs, 'Jobs'],
          [checks, 'Assertions'],
          [blocked, 'Blocked'],
          [omissions.reduce((n, group) => n + group.entries.length, 0), 'Omitted'],
        ].map(([value, label]) => (
          <div key={label}>
            <strong>{value}</strong>
            <span className="muted small-text">{label}</span>
          </div>
        ))}
      </div>
      {plan.truncated && (
        <Notice tone="danger">
          This plan is incomplete.{' '}
          {slice
            ? 'Reduce Rows per slice or narrow the filters. Changing slice size moves the row boundaries.'
            : !onPreviewSlice
              ? 'Narrow the case or expected behavior filters.'
              : pairwise
                ? 'Narrow the filters. To preview one slice, choose a coverage policy other than Pairwise.'
                : 'Narrow the filters or preview one slice of the configuration grid.'}
          {!slice && !pairwise && onPreviewSlice && (
            <div>
              <Button small onClick={onPreviewSlice}>
                Preview slice 1 with 64 rows
              </Button>
            </div>
          )}
        </Notice>
      )}
      {!plan.truncated && jobs === 0 && (
        <Notice tone="warning">
          {slice
            ? 'No jobs match this slice. Check the omissions or preview another slice.'
            : 'No jobs match this scope. Review the omissions or change the filters.'}
        </Notice>
      )}
      {jobs > 0 && jobs === blocked && (
        <Notice tone="warning">
          All jobs are blocked. Starting will record the blockers without executing the cases.
        </Notice>
      )}
      {plan.warnings
        .filter((warning) => warning !== rangeNotice)
        .map((warning, i) => (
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
      {groups.map(({ label, entries }) => (
        <details className="launch-omissions" key={label}>
          <summary>
            {label} ({count(entries.length, 'combination')})
          </summary>
          <Windowed
            entries={entries}
            render={(entry) => (
              <div key={entry.key}>
                <strong>{entry.behavior || entry.action}</strong>
                {entry.disposition !== 'missing' && ' · ' + humanize(entry.disposition)}
                <div className="muted">
                  {[pairs(entry.config), displayReason(entry.reason)].filter(Boolean).join(' · ')}
                </div>
              </div>
            )}
          />
        </details>
      ))}
      {jobs > 0 && (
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
      <span className="muted mono small-text" title={plan.digest}>
        Plan {plan.digest.slice(0, 16)}
      </span>
    </section>
  )
}
