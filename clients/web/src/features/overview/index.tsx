import { useEffect, useMemo, useState } from 'react'
import {
  ArrowRight,
  Bot,
  ChevronRight,
  CircleCheck,
  GitCompare,
  Grid3X3,
  Layers,
  ListChecks,
  MessageCircle,
  Play,
  Server,
  type LucideIcon,
} from 'lucide-react'
import type { Incident, Run, RunSummary } from '../../generated'
import { pathFor, type Page } from '../../routes'
import { HistoryControl } from '../../shell/HistoryControl'
import {
  Button,
  Notice,
  PageHeader,
  Status,
  errorMessage,
  shortId,
  timeAgo,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { compareRuns } from '../execution/comparison'
import { displayOutput } from '../execution/output'
import { Breakdown, Elapsed, scopeLabel } from '../execution/summary'
import { disabledCaseLookup } from '../matrix/disabled'
import { markerLabels } from '../matrix/projection'
import { profileConflict } from '../resources/records'
import { count } from '../resources/shared'
import './overview.css'

function Setup() {
  const {
    snapshot: { definition },
    bindings,
    target,
    isOwner,
    canWrite,
    launch,
    navigate,
  } = useWorkspace()
  const ready = definition.hosts.some((host) => {
    if (host.disabled || !host.test || !host.binding) return false
    const profile = bindings.find((item) => item.key === host.binding)
    return profile?.enabled && !profileConflict(host, profile)
  })
  const agent = definition.agents.find((a) => a.role === 'coordinator' && !a.disabled)
  const steps = [
    {
      title: 'Connect a test Host',
      description: 'Choose a local or SSH profile and declare its resources.',
      complete: ready,
      action: () => navigate('hosts', isOwner && !definition.hosts.length ? '~new' : undefined),
    },
    {
      title: 'Define expected behavior',
      description: 'Add actions and their observable outcomes to the matrix.',
      complete: definition.behaviors.length > 0,
      action: () => navigate('matrix'),
    },
    {
      title: 'Prepare a test case',
      description: 'Choose the steps that exercise each behavior.',
      complete: definition.cases.some((c) => !c.disabled),
      action: () => navigate('cases', canWrite && !definition.cases.length ? '~new' : undefined),
    },
  ]
  return (
    <section className="setup">
      <div className="spread">
        <h2>First run</h2>
        <span className="muted small-text">
          {steps.filter((s) => s.complete).length} of {steps.length} ready
        </span>
      </div>
      <div className="setup-list">
        {steps.map((step, index) => (
          <button type="button" key={step.title} onClick={step.action}>
            {step.complete ? (
              <CircleCheck className="setup-ready" size={22} aria-label="Ready" />
            ) : (
              <span className="setup-number">{index + 1}</span>
            )}
            <span>
              <strong>{step.title}</strong>
              <span className="muted">{step.description}</span>
            </span>
            <ChevronRight size={16} aria-hidden />
          </button>
        ))}
      </div>
      {canWrite && (
        <div className="setup-actions">
          <Button icon={Play} onClick={() => launch()}>
            Preview a run
          </Button>
          {agent && (
            <Button
              variant="quiet"
              icon={Bot}
              onClick={() => navigate('chat', agent.key, '~discover')}
            >
              Discover with Coordinator
            </Button>
          )}
        </div>
      )}
      {!isOwner && !ready && !target.archived && (
        <Notice>A Target owner can add or bind a Host.</Notice>
      )}
    </section>
  )
}

function Inventory() {
  const {
    snapshot: { definition },
    target,
  } = useWorkspace()
  const disabled = definition.cases.filter((test) => test.disabled).length
  const rows: [Page, LucideIcon, number][] = [
    ['hosts', Server, definition.hosts.length],
    ['matrix', Grid3X3, definition.behaviors.length],
    ['cases', ListChecks, definition.cases.length],
    ['campaigns', Layers, definition.campaigns.filter((c) => !c.retired).length],
    ['agents', Bot, definition.agents.filter((a) => !a.disabled).length],
  ]
  const names: Partial<Record<Page, string>> = {
    hosts: 'Hosts',
    matrix: 'Behaviors',
    cases: 'Test cases',
    campaigns: 'Active campaigns',
    agents: 'Enabled Agents',
  }
  return (
    <section className="overview-inventory">
      <h2>Inventory</h2>
      {rows.map(([page, Icon, count]) => (
        <a key={page} href={pathFor(target.id, page)}>
          <Icon size={16} aria-hidden />
          <span>
            {names[page]}
            {page === 'cases' && disabled > 0 && (
              <span className="muted small-text"> · {disabled} disabled</span>
            )}
          </span>
          <strong>{count}</strong>
          <ChevronRight size={14} aria-hidden />
        </a>
      ))}
      <a href={pathFor(target.id, 'settings', 'revisions')} className="revision-link">
        <GitCompare size={16} aria-hidden />
        Definition history
        <span className="mono small-text">r{target.revision}</span>
      </a>
    </section>
  )
}

function Latest({ run }: { run: Run }) {
  const { target, navigate } = useWorkspace()
  const { counts, coverage, verdict } = run.assessment
  return (
    <section className="latest-run">
      <div className="spread">
        <div className="toolbar">
          <h2>Latest run</h2>
          <a className="mono small-text" href={pathFor(target.id, 'runs', run.id)}>
            {shortId(run.id)}
          </a>
          <Status status={run.status} />
          {run.assessment.checks.some((check) => check.provisional) && (
            <Status status="warning" label="Provisional" />
          )}
        </div>
        <span className="muted small-text" title={timestamp(run.created_at)}>
          {timeAgo(run.created_at)}
        </span>
      </div>
      <div className="latest-results">
        <div>
          <div className="latest-count">
            <strong>{coverage.evaluated}</strong>
            <span className="muted">/ {coverage.selected}</span>
          </div>
          <div className="small-text muted">Obligations evaluated</div>
        </div>
        <div>
          <div className="spread">
            <span className="small-text muted">Overall verdict</span>
            <Status status={verdict} />
          </div>
          <Breakdown counts={counts} />
        </div>
      </div>
      <div className="latest-footer spread">
        <span className="muted">
          {scopeLabel(run.plan.scope)} · {run.jobs.length} {run.jobs.length === 1 ? 'job' : 'jobs'}{' '}
          · <Elapsed work={run} />
        </span>
        <div className="toolbar">
          <Button small onClick={() => navigate('matrix', run.id)}>
            {run.finished_at ? 'Frozen matrix' : 'Live matrix'}
          </Button>
          <Button small onClick={() => navigate('runs', run.id)}>
            Open run <ArrowRight size={14} aria-hidden />
          </Button>
        </div>
      </div>
    </section>
  )
}

export function comparisonFor(runs: RunSummary[]) {
  const [latest, ...earlier] = runs
  if (!latest) return undefined
  const scope = JSON.stringify(latest.scope)
  return earlier.find(
    (previous) =>
      previous.finished_at &&
      previous.target_id === latest.target_id &&
      JSON.stringify(previous.scope) === scope,
  )
}

function UnmappedBehaviors() {
  const {
    snapshot: { definition },
    target,
  } = useWorkspace()
  // A passing campaign can omit behaviors entirely. This is a reference check
  // on the working revision. The planner resolves applicability in the matrix.
  const groups = useMemo(() => {
    const enabled = new Set<string>()
    const disabled = new Set<string>()
    for (const test of definition.cases) {
      const referenced = test.disabled ? disabled : enabled
      for (const step of test.steps) for (const behavior of step.behaviors) referenced.add(behavior)
    }
    const unmapped = definition.behaviors.filter(({ key }) => !enabled.has(key))
    return [
      {
        label: 'No linked case',
        status: 'warning',
        items: unmapped.filter((b) => !disabled.has(b.key)),
      },
      {
        label: 'Disabled cases only',
        status: 'disabled',
        items: unmapped.filter((b) => disabled.has(b.key)),
      },
    ]
  }, [definition])
  return groups.map(({ label, status, items }) => {
    const first = items[0]
    if (!first) return null
    return (
      <a
        key={label}
        className="overview-issue"
        href={pathFor(target.id, 'matrix', undefined, first.key)}
      >
        <Status status={status} label={label} />
        <span>
          {first.name || first.key}
          <span className="muted small-text">
            Working matrix · {count(items.length, 'behavior')}
          </span>
        </span>
        <ChevronRight size={15} aria-hidden />
      </a>
    )
  })
}

function Attention({ run }: { run: Run }) {
  const { api, target, runs, eventTick, hasOlderRuns } = useWorkspace()
  const [incidents, setIncidents] = useState<Incident[]>()
  const [failed, setFailed] = useState('')
  const previous = comparisonFor(runs)
  const [prior, setPrior] = useState<Run>()
  const baseline = prior?.id === previous?.id ? prior : undefined
  const rows = useMemo(() => compareRuns(run, baseline), [run, baseline])
  const changed = rows.filter((row) => row.change && row.change !== 'same')
  const issues = [
    'fail',
    'error',
    'blocked',
    'inconclusive',
    'missing',
    'unspecified',
    'unavailable',
  ]
  if (run.finished_at) issues.push('not_run')
  const hasDisabledCase = useMemo(
    () => disabledCaseLookup(run.plan.definition, run.plan.scope.host),
    [run.plan],
  )
  let disabled = 0
  const attention = rows.flatMap(({ current }) => {
    if (!current || !issues.includes(current.state)) return []
    if (!hasDisabledCase(current.fact)) return [current]
    disabled++
    return []
  })
  useEffect(() => {
    const request = new AbortController()
    api
      .incidents(request.signal)
      .then((items) => {
        if (!request.signal.aborted) {
          setIncidents(items.filter((item) => !['resolved', 'dismissed'].includes(item.status)))
          setFailed('')
        }
      })
      .catch((reason) => {
        if (!request.signal.aborted) setFailed(errorMessage(reason))
      })
    return () => request.abort()
  }, [api, eventTick])
  useEffect(() => {
    if (!previous) return
    const request = new AbortController()
    api
      .run(previous.id, request.signal)
      .then((value) => {
        if (!request.signal.aborted && value.target_id === target.id) setPrior(value)
      })
      .catch(() => {
        if (!request.signal.aborted) setPrior(undefined)
      })
    return () => request.abort()
  }, [api, previous?.id, target.id])
  return (
    <section className="overview-attention">
      <div className="spread">
        <h2>Review</h2>
        <a href={pathFor(target.id, 'results', run.id, previous?.id)}>
          Results <ArrowRight size={14} aria-hidden />
        </a>
      </div>
      {!previous && hasOlderRuns && (
        <div className="overview-delta">
          No completed comparison for this scope in loaded history.
          <HistoryControl />
        </div>
      )}
      {previous && (
        <a className="overview-delta" href={pathFor(target.id, 'results', run.id, previous.id)}>
          <GitCompare size={16} aria-hidden />
          {baseline
            ? (changed.length === 0
                ? 'No changes'
                : changed.length + (changed.length === 1 ? ' change' : ' changes')) + ' since'
            : 'Compare with'}
          <span className="mono">{shortId(previous.id)}</span>
        </a>
      )}
      {failed && <Notice tone="warning">Incidents unavailable. {failed}</Notice>}
      {incidents && incidents.length > 0 && (
        <a className="overview-issue" href={pathFor(target.id, 'incidents', incidents[0].id)}>
          <Status status="blocked" label={incidents.length + ' open'} />
          <span>{incidents[0].title}</span>
          <ChevronRight size={15} aria-hidden />
        </a>
      )}
      {attention.slice(0, 4).map(({ key, fact, state, label, config }) => (
        <a
          className="overview-issue"
          key={key}
          href={pathFor(
            target.id,
            'matrix',
            run.id,
            JSON.stringify({
              ...(fact.behavior ? { behavior: fact.behavior } : { action: fact.action }),
              configuration: fact.config,
            }),
          )}
        >
          <Status status={state === 'missing' ? 'warning' : state} label={markerLabels[state]} />
          <span>
            {label}
            <span className="muted small-text">
              {config}
              {(fact.result?.reason || fact.reason) &&
                ' · ' + displayOutput(fact.result?.reason || fact.reason)}
            </span>
          </span>
          <ChevronRight size={15} aria-hidden />
        </a>
      ))}
      {disabled > 0 && (
        <p className="muted">
          This run omitted {count(disabled, 'combination')} with a disabled case.
        </p>
      )}
      {!failed && incidents?.length === 0 && !attention.length && disabled === 0 && (
        <p className="muted">No issues recorded in this run. No open incidents.</p>
      )}
      {attention.length > 4 && (
        <a href={pathFor(target.id, 'results', run.id)}>
          Review all {attention.length} observations
        </a>
      )}
      <UnmappedBehaviors />
    </section>
  )
}

function RecentRuns() {
  const { runs, target } = useWorkspace()
  return (
    <section className="overview-history">
      <div className="spread">
        <h2>Recent runs</h2>
        <a href={pathFor(target.id, 'runs')}>
          All runs <ArrowRight size={14} aria-hidden />
        </a>
      </div>
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Run</th>
              <th>Scope</th>
              <th>State</th>
              <th>Jobs finished</th>
              <th>Verdicts</th>
              <th>Started</th>
            </tr>
          </thead>
          <tbody>
            {runs.slice(0, 5).map((run) => (
              <tr key={run.id}>
                <td>
                  <a className="mono small-text" href={pathFor(target.id, 'runs', run.id)}>
                    {shortId(run.id)}
                  </a>
                </td>
                <td>{scopeLabel(run.scope)}</td>
                <td>
                  <Status status={run.status} />
                </td>
                <td>
                  {run.finished_jobs} / {run.job_count}
                </td>
                <td>
                  <Breakdown counts={run.counts} compact />
                </td>
                <td
                  className="muted small-text"
                  title={run.started_at ? timestamp(run.started_at) : undefined}
                >
                  {run.started_at ? timeAgo(run.started_at) : '—'}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  )
}

export function OverviewPage() {
  const { target, latestRun, navigate } = useWorkspace()
  return (
    <div className="overview">
      <PageHeader
        title="Overview"
        description={target.description || target.source || undefined}
        actions={
          <Button icon={MessageCircle} onClick={() => navigate('chat')}>
            Open chat
          </Button>
        }
      />
      {latestRun && <Latest run={latestRun} />}
      <div className="overview-split">
        {latestRun ? <Attention run={latestRun} /> : <Setup />}
        <Inventory />
      </div>
      {latestRun && <RecentRuns />}
    </div>
  )
}
