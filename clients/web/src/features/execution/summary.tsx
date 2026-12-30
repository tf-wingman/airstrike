import { useEffect, useState } from 'react'
import type {
  ConfigurationSlice,
  Counts,
  Job,
  LaunchScope,
  Plan,
  Run,
  Verdict,
} from '../../generated'
import { Notice, Status, duration, humanize, timestamp } from '../../ui'
import { terminal } from './controls'
import './summary.css'

export const verdicts: Verdict[] = [
  'fail',
  'error',
  'blocked',
  'inconclusive',
  'running',
  'not_run',
  'pass',
]

export function sliceLabel(slice: ConfigurationSlice) {
  return `Slice ${slice.number} (size ${slice.rows})`
}

export function scopeLabel(scope: LaunchScope) {
  const parts: string[] = []
  if (scope.matrix) parts.push('Matrix ' + scope.matrix)
  if (scope.campaign) parts.push('Campaign ' + scope.campaign)
  if (scope.host) parts.push('Host ' + scope.host)
  if (scope.cases.length)
    parts.push(
      scope.cases.length === 1 ? 'Test case ' + scope.cases[0] : scope.cases.length + ' test cases',
    )
  if (scope.behaviors.length)
    parts.push(
      scope.behaviors.length === 1
        ? 'Expected behavior ' + scope.behaviors[0]
        : scope.behaviors.length + ' expected behaviors',
    )
  if (scope.matrix) {
    // History summaries have the frozen selectors but no matrix definition.
    // Show the selected values without assuming the filters cover every axis.
    const axes = Object.entries(scope.when).filter(
      ([key, values]) => !(key === 'host' && values.length === 1 && values[0] === scope.host),
    )
    for (const [key, values] of axes.slice(0, 3))
      parts.push(values.length === 1 ? key + '=' + values[0] : key + ' × ' + values.length)
    if (axes.length > 3) parts.push('+' + (axes.length - 3) + ' more')
  } else if (Object.keys(scope.when).length) parts.push('Filtered')
  if (!parts.length) parts.push('Target')
  if (scope.slice) parts.push(sliceLabel(scope.slice))
  return parts.join(' · ')
}

export function sliceRange({ scope, configuration_range: range }: Plan) {
  if (!scope.slice || !range) return ''
  const rows = `${range.first.toLocaleString()}–${range.last.toLocaleString()} of ${range.total.toLocaleString()}`
  return `Slice ${scope.slice.number.toLocaleString()} of ${range.slices.toLocaleString()} · Configuration rows ${rows} before exclusions`
}

export function Elapsed({ work }: { work: Pick<Job, 'started_at' | 'finished_at' | 'status'> }) {
  const [now, setNow] = useState(Date.now)
  const ticking = work.started_at && !work.finished_at && !terminal(work.status)
  useEffect(() => {
    if (!ticking) return
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [ticking])
  if (!work.started_at || (!ticking && !work.finished_at)) return <>—</>
  const end = work.finished_at ? Date.parse(work.finished_at) : now
  return (
    <span title={'Started ' + timestamp(work.started_at)}>
      {duration(end - Date.parse(work.started_at))}
    </span>
  )
}

export function Breakdown({ counts, compact = false }: { counts: Counts; compact?: boolean }) {
  const displayed = verdicts.filter((state) => counts[state] > 0)
  if (!displayed.length) return <span className="small-text muted">No selection</span>
  return (
    <div className="execution-counts">
      <div aria-hidden className="execution-bar">
        {displayed.map((state) => (
          <span key={state} data-state={state} style={{ flexGrow: counts[state] }} />
        ))}
      </div>
      <div className="toolbar">
        {displayed.map((state) => (
          <span className="row small-text" key={state} title={humanize(state)}>
            <span aria-hidden={!compact}>
              <Status status={state} compact label={humanize(state)} />
            </span>
            {counts[state]}
            {!compact && ' ' + humanize(state).toLowerCase()}
          </span>
        ))}
      </div>
    </div>
  )
}

const percent = new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 1 })

export function Ratio({
  title,
  numerator,
  denominator,
  units,
}: {
  title: string
  numerator: number
  denominator: number | null
  units: string
}) {
  return (
    <div>
      <dt>{title}</dt>
      <dd>
        {denominator && numerator <= denominator
          ? percent.format(numerator / denominator)
          : 'Unavailable'}
      </dd>
      <dd className="small-text muted">
        {numerator} / {denominator ?? 'unknown'} {units}
      </dd>
    </div>
  )
}

export function Coverage({ run }: { run: Run }) {
  const { coverage, counts, checks } = run.assessment
  const truncated = run.plan.truncated || coverage.truncated
  // Mirror the canonical report. All checks in a trial must have usable
  // evidence and additional attempts never increase the denominator.
  const usable = new Map<string, boolean>()
  for (const check of checks) {
    const observed = !!check.attempt_id && ['pass', 'fail', 'inconclusive'].includes(check.verdict)
    usable.set(check.trial_id, (usable.get(check.trial_id) ?? true) && observed)
  }
  return (
    <>
      {run.plan.scope.slice && (
        <Notice>
          {sliceRange(run.plan) || scopeLabel(run.plan.scope)}. Coverage applies to this slice only.
        </Notice>
      )}
      {truncated && (
        <Notice tone="warning">Planning stopped early. The full scope is unknown.</Notice>
      )}
      <dl className="execution-coverage">
        <Ratio
          title="Selection"
          numerator={coverage.selected}
          denominator={truncated ? null : coverage.applicable}
          units="applicable obligations"
        />
        <Ratio
          title="Evaluated"
          numerator={coverage.evaluated}
          denominator={coverage.selected}
          units="selected obligations"
        />
        <Ratio
          title="Agreement"
          numerator={counts.pass}
          denominator={coverage.evaluated}
          units="evaluated obligations"
        />
        <Ratio
          title="Trial completion"
          numerator={[...usable.values()].filter(Boolean).length}
          denominator={run.plan.assignments.reduce((total, item) => total + item.trials, 0)}
          units="planned trials"
        />
        <Ratio
          title="Accounted for"
          numerator={run.jobs.filter((job) => terminal(job.status)).length}
          denominator={run.plan.assignments.length}
          units="planned jobs"
        />
      </dl>
      {(coverage.gaps > 0 || coverage.missing > 0) && (
        <Notice tone="warning">
          {coverage.gaps} unspecified · {coverage.missing} missing cases
        </Notice>
      )}
    </>
  )
}
