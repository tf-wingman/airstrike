import { useEffect, useState } from 'react'
import type { Assessment, Counts, Job, LaunchScope, Verdict } from '../../generated'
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

export function scopeLabel(scope: LaunchScope) {
  const parts: string[] = []
  if (scope.campaign) parts.push('Campaign ' + scope.campaign)
  if (scope.host) parts.push('Host ' + scope.host)
  if (scope.cases.length)
    parts.push(scope.cases.length === 1 ? 'Case ' + scope.cases[0] : scope.cases.length + ' cases')
  if (scope.behaviors.length)
    parts.push(
      scope.behaviors.length === 1
        ? 'Behavior ' + scope.behaviors[0]
        : scope.behaviors.length + ' behaviors',
    )
  if (Object.keys(scope.when).length) parts.push('Filtered')
  return parts.join(' · ') || 'Target'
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
            <Status status={state} compact label={humanize(state)} />
            {counts[state]}
            {!compact && ' ' + humanize(state).toLowerCase()}
          </span>
        ))}
      </div>
    </div>
  )
}

const percent = new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 1 })

function Ratio({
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
      <dd>{denominator ? percent.format(numerator / denominator) : 'Unavailable'}</dd>
      <dd className="small-text muted">
        {numerator} / {denominator ?? 'unknown'} {units}
      </dd>
    </div>
  )
}

export function Coverage({ assessment }: { assessment: Assessment }) {
  const { coverage, counts } = assessment
  return (
    <>
      {coverage.truncated && (
        <Notice tone="warning">Planning stopped early. The full scope is unknown.</Notice>
      )}
      <dl className="execution-coverage">
        <Ratio
          title="Selection"
          numerator={coverage.selected}
          denominator={coverage.truncated ? null : coverage.applicable}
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
        <div>
          <dt>Specification gaps</dt>
          <dd>{coverage.gaps}</dd>
          <dd className="small-text muted">
            {coverage.missing} missing · {coverage.excluded} excluded
          </dd>
        </div>
      </dl>
    </>
  )
}
