import { useMemo, useState } from 'react'
import {
  ArrowLeft,
  ChartNoAxesCombined,
  ClipboardList,
  Grid2X2,
  ListChecks,
  Logs,
  RefreshCw,
} from 'lucide-react'
import type { Counts, Job, Run, State } from '../../generated'
import { pathFor } from '../../routes'
import { HistoryControl } from '../../shell/HistoryControl'
import { pageSize } from '../../shell/history'
import {
  Button,
  Empty,
  Notice,
  PageHeader,
  Search,
  Status,
  humanize,
  shortId,
  timeAgo,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { configLabel } from '../matrix/projection'
import { terminal, Controls } from './controls'
import { RunLogs } from './evidence'
import { JobDetail } from './job'
import { steps } from './steps'
import { Output } from './output'
import { useRun } from './run-data'
import { Breakdown, Elapsed, scopeLabel, sliceRange } from './summary'
import './runs.css'

const emptyFilter = { query: '', state: '', host: '', limit: pageSize }
type Filter = typeof emptyFilter

function matches(filter: Filter, row: { status: State; hosts: string[] }, terms: string[]) {
  const query = filter.query.trim().toLowerCase()
  return (
    (!filter.state || filter.state === row.status) &&
    (!filter.host || row.hosts.includes(filter.host)) &&
    (!query || [...terms, ...row.hosts].some((value) => value.toLowerCase().includes(query)))
  )
}

function Filters({
  label,
  filter,
  setFilter,
  hosts,
  states,
  total,
  visible,
}: {
  label: string
  filter: Filter
  setFilter: (next: Filter) => void
  hosts: string[]
  states: State[]
  total: number
  visible: number
}) {
  const update = (next: Partial<Filter>) =>
    setFilter({ ...filter, ...next, limit: emptyFilter.limit })
  return (
    <div className="toolbar">
      <Search
        value={filter.query}
        onChange={(query) => update({ query })}
        placeholder={'Search ' + label + '…'}
      />
      <select
        aria-label="Filter by state"
        value={filter.state}
        onChange={(e) => update({ state: e.target.value })}
      >
        <option value="">All states</option>
        {[...new Set([...states, filter.state])]
          .filter(Boolean)
          .sort()
          .map((value) => (
            <option key={value} value={value}>
              {humanize(value)}
            </option>
          ))}
      </select>
      <select
        aria-label="Filter by Host"
        value={filter.host}
        onChange={(e) => update({ host: e.target.value })}
      >
        <option value="">All Hosts</option>
        {[...new Set([...hosts, filter.host])]
          .filter(Boolean)
          .sort()
          .map((host) => (
            <option key={host} value={host}>
              {host}
            </option>
          ))}
      </select>
      {(filter.query || filter.state || filter.host) && (
        <Button variant="quiet" onClick={() => setFilter(emptyFilter)}>
          Clear filters
        </Button>
      )}
      <span className="small-text muted">
        {visible} of {total}
      </span>
    </div>
  )
}

function History({ filter, setFilter }: { filter: Filter; setFilter: (next: Filter) => void }) {
  const { target, runs: recent, openRuns, hasOlderRuns, canWrite, stale } = useWorkspace()
  const [openOnly, setOpenOnly] = useState(false)
  const active = openRuns ?? recent.filter((run) => !terminal(run.status))
  const runs = openOnly ? active : recent
  const partial = hasOlderRuns && !openOnly
  const filtered = runs.filter((run) =>
    matches(filter, { status: run.status, hosts: [...run.hosts, run.scope.host] }, [
      run.id,
      run.actor,
      run.source_revision,
      scopeLabel(run.scope),
      ...run.cases,
    ]),
  )
  const reason = stale
    ? 'Reconnect to start a run.'
    : target.archived
      ? 'Restore this archived Target to start a run.'
      : !canWrite
        ? 'Operator access is required.'
        : ''
  return (
    <>
      <PageHeader
        title="Runs"
        description={
          hasOlderRuns || openOnly
            ? active.length + ' open across this Target'
            : runs.length
              ? runs.length +
                (runs.length === 1 ? ' run' : ' runs') +
                ' · ' +
                active.length +
                ' open'
              : 'Run history for ' + target.name
        }
        actions={
          (openOnly || (hasOlderRuns && active.length > 0)) && (
            <Button
              onClick={() => {
                setOpenOnly(!openOnly)
                setFilter(emptyFilter)
              }}
            >
              {openOnly ? 'Back to history' : 'View all open runs'}
            </Button>
          )
        }
      />
      {openOnly && !active.length ? (
        <Empty title="No open runs" />
      ) : !runs.length ? (
        <Empty
          icon={ClipboardList}
          title="No runs yet"
          description={reason || 'Start a run for this Target, a campaign or a pinned Host.'}
        />
      ) : (
        <div className="stack">
          {!openOnly && (
            <HistoryControl
              onLoad={() => setFilter({ ...filter, limit: filter.limit + pageSize })}
            />
          )}
          <Filters
            filter={filter}
            setFilter={setFilter}
            label={partial ? 'loaded runs' : openOnly ? 'open runs' : 'runs'}
            states={runs.map((run) => run.status)}
            hosts={runs.flatMap((run) => [...run.hosts, run.scope.host])}
            total={runs.length}
            visible={Math.min(filtered.length, filter.limit)}
          />
          {!filtered.length ? (
            <Empty
              title={partial ? 'No matches in loaded runs' : 'No matching runs'}
              description={
                partial
                  ? 'Load older runs or adjust the filters.'
                  : 'Try a different Host, case or state.'
              }
            />
          ) : (
            <div className="table-wrap">
              <table className="execution-table" aria-label="Run history">
                <thead>
                  <tr>
                    <th>Run and scope</th>
                    <th>Obligations</th>
                    <th>State</th>
                    <th>Jobs finished</th>
                    <th>Revision</th>
                    <th>Created</th>
                    <th>Elapsed</th>
                  </tr>
                </thead>
                <tbody>
                  {filtered.slice(0, filter.limit).map((run) => (
                    <tr key={run.id}>
                      <th scope="row">
                        <a href={pathFor(target.id, 'runs', run.id)} className="execution-link">
                          <span>{scopeLabel(run.scope)}</span>
                          <span className="small-text muted">
                            <code title={run.id}>{shortId(run.id)}</code> · {run.actor}
                          </span>
                        </a>
                      </th>
                      <td>
                        <a
                          href={pathFor(target.id, 'results', run.id)}
                          className="execution-results-link"
                        >
                          <span className="sr-only">Results for {shortId(run.id)} </span>
                          <Breakdown counts={run.counts} compact />
                        </a>
                      </td>
                      <td>
                        <Status status={run.status} />
                      </td>
                      <td>
                        {run.finished_jobs} / {run.job_count}
                      </td>
                      <td>
                        <code className="execution-revision truncate" title={run.source_revision}>
                          {run.source_revision || '—'}
                        </code>
                      </td>
                      <td>
                        <time dateTime={run.created_at} title={timestamp(run.created_at)}>
                          {timeAgo(run.created_at)}
                        </time>
                      </td>
                      <td>
                        <Elapsed work={run} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {filtered.length > filter.limit && (
            <Button onClick={() => setFilter({ ...filter, limit: filter.limit + 50 })}>
              Show more runs
            </Button>
          )}
        </div>
      )}
    </>
  )
}

function RunPlan({ run }: { run: Run }) {
  const { target } = useWorkspace()
  const { plan, jobs } = run
  const { scope } = plan
  return (
    <>
      <dl className="execution-details">
        <div>
          <dt>Jobs finished</dt>
          <dd>
            {jobs.filter((job) => terminal(job.status)).length} / {jobs.length}
          </dd>
        </div>
        <div>
          <dt>Elapsed</dt>
          <dd>
            <Elapsed work={run} />
          </dd>
        </div>
        <div>
          <dt>Source revision</dt>
          <dd>
            <code>{plan.source_revision || 'Unspecified'}</code>
          </dd>
        </div>
        <div>
          <dt>Started by</dt>
          <dd>{run.actor}</dd>
        </div>
        {run.parent_run_id && (
          <div>
            <dt>Original run</dt>
            <dd>
              <a href={pathFor(target.id, 'runs', run.parent_run_id)}>
                {shortId(run.parent_run_id)}
              </a>
            </dd>
          </div>
        )}
      </dl>
      {plan.warnings.length > 0 && (
        <Notice tone="warning">
          {plan.warnings.map((warning, index) => (
            <p key={index}>
              <Output text={warning} />
            </p>
          ))}
        </Notice>
      )}
      <details className="execution-disclosure">
        <summary>Frozen plan · revision {plan.revision}</summary>
        <dl className="execution-values">
          <dt>Source</dt>
          <dd>{plan.source || 'Unspecified'}</dd>
          <dt>Compiler</dt>
          <dd>{plan.compiler}</dd>
          <dt>Plan digest</dt>
          <dd>
            <code>{plan.digest}</code>
          </dd>
          <dt>Run ID</dt>
          <dd>
            <code>{run.id}</code>
          </dd>
          <dt>Policy</dt>
          <dd>
            {humanize(
              scope.policy ??
                plan.definition.campaigns.find((item) => item.key === scope.campaign)?.policy ??
                'default',
            )}
          </dd>
          <dt>Seed</dt>
          <dd>{scope.seed}</dd>
          {scope.matrix && (
            <>
              <dt>Spec matrix</dt>
              <dd>
                {plan.definition.matrices?.find((m) => m.key === scope.matrix)?.name ||
                  scope.matrix}
              </dd>
            </>
          )}
          {scope.slice && (
            <>
              <dt>Configuration slice</dt>
              <dd>{sliceRange(plan) || scopeLabel(scope)}</dd>
            </>
          )}
          <dt>Test cases</dt>
          <dd>{scope.cases.join(', ') || 'All in scope'}</dd>
          <dt>Expected behaviors</dt>
          <dd>{scope.behaviors.join(', ') || 'All in scope'}</dd>
          <dt>Parameters</dt>
          <dd>
            {Object.entries(scope.when)
              .map(([key, values]) => key + '=' + values.join(', '))
              .join(' · ') || 'All in scope'}
          </dd>
          <dt>Completed</dt>
          <dd>{run.finished_at ? timestamp(run.finished_at) : 'Pending'}</dd>
        </dl>
      </details>
    </>
  )
}

function jobCounts(run: Run) {
  const byAssignment = new Map<string, Counts>()
  for (const check of run.assessment.checks) {
    const counts = byAssignment.get(check.assignment_key) ?? {
      pass: 0,
      fail: 0,
      error: 0,
      blocked: 0,
      running: 0,
      inconclusive: 0,
      not_run: 0,
    }
    counts[check.verdict]++
    byAssignment.set(check.assignment_key, counts)
  }
  return byAssignment
}

function JobState({ job, current }: { job: Job; current?: string }) {
  return (
    <>
      <Status status={job.status} />
      {(job.cutoff || job.held) && (
        <div className="muted small-text">
          {job.cutoff ? 'Permanent cutoff' : 'Paused individually'}
        </div>
      )}
      {job.quarantined && (
        <div>
          <Status status="quarantined" />
        </div>
      )}
      {job.reason ? (
        <div className="execution-reason muted small-text">
          <Output text={job.reason} />
        </div>
      ) : (
        current && <div className="small-text muted">{current}</div>
      )}
    </>
  )
}

function Jobs({
  run,
  filter,
  setFilter,
}: {
  run: Run
  filter: Filter
  setFilter: (next: Filter) => void
}) {
  const { target } = useWorkspace()
  const counts = useMemo(() => jobCounts(run), [run])
  const assignments = new Map(run.plan.assignments.map((item) => [item.key, item]))
  const cases = new Map(run.plan.definition.cases.map((item) => [item.key, item]))
  const filtered = run.jobs
    .map((job) => {
      const assignment = assignments.get(job.assignment_key)
      const test = assignment && cases.get(assignment.case)
      const name = test?.name || assignment?.case || job.assignment_key
      const config = assignment ? configLabel(assignment.config) : 'Unknown configuration'
      return { job, assignment, test, name, config }
    })
    .filter(({ job, assignment, name, config }) =>
      matches(filter, { status: job.status, hosts: [job.host, job.build_host] }, [
        name,
        config,
        job.id,
        job.reason,
        assignment?.case ?? '',
      ]),
    )
  return (
    <>
      <Filters
        label="jobs"
        filter={filter}
        setFilter={setFilter}
        states={run.jobs.map((job) => job.status)}
        hosts={run.jobs.flatMap((job) => [job.host, job.build_host])}
        total={run.jobs.length}
        visible={Math.min(filter.limit, filtered.length)}
      />
      {!filtered.length ? (
        <Empty
          title="No matching jobs"
          description="Try a different case, configuration or state."
        />
      ) : (
        <div className="table-wrap">
          <table className="execution-table" aria-label="Jobs">
            <thead>
              <tr>
                <th>Case and configuration</th>
                <th>Trial assertions</th>
                <th>State</th>
                <th>Host</th>
                <th>Attempts</th>
                <th>Elapsed</th>
              </tr>
            </thead>
            <tbody>
              {filtered.slice(0, filter.limit).map(({ job, assignment, test, name, config }) => {
                const attempts = job.trials.flatMap((trial) => trial.attempts)
                const current = attempts.find((item) =>
                  ['running', 'stopping', 'aborting'].includes(item.status),
                )
                const checks = counts.get(job.assignment_key)
                return (
                  <tr key={job.id}>
                    <th scope="row">
                      <a
                        href={pathFor(target.id, 'runs', run.id, job.id)}
                        className="execution-link"
                      >
                        <span>{name}</span>
                        <span className="small-text muted">
                          <code title={job.id}>{shortId(job.id)}</code> · {config}
                        </span>
                      </a>
                    </th>
                    <td>{checks ? <Breakdown counts={checks} compact /> : '—'}</td>
                    <td>
                      <JobState
                        job={job}
                        current={
                          current && steps(test, assignment)[current.observations.length]?.name
                        }
                      />
                    </td>
                    <td>
                      {job.host || '—'}
                      {job.build_host && (
                        <div className="muted small-text">Build · {job.build_host}</div>
                      )}
                    </td>
                    <td>{attempts.length}</td>
                    <td>
                      <Elapsed work={job} />
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
      {filter.limit < filtered.length && (
        <Button onClick={() => setFilter({ ...filter, limit: filter.limit + 50 })}>
          Show more jobs
        </Button>
      )}
    </>
  )
}

function RunWorkspace({ id }: { id: string }) {
  const { target, route, navigate } = useWorkspace()
  const { run, stale, error, reload, onUpdate } = useRun(id)
  const [filter, setFilter] = useState(emptyFilter)
  const [logs, setLogs] = useState(false)
  const job = route.sub && run?.jobs.find((item) => item.id === route.sub)
  const back = (
    <a className="execution-back" href={pathFor(target.id, 'runs')}>
      <ArrowLeft size={14} />
      All runs
    </a>
  )
  if (!run)
    return (
      <>
        {back}
        <PageHeader title={'Run ' + shortId(id)} />
        {error ? (
          <Empty
            title="Run unavailable"
            description={error}
            action={
              <Button icon={RefreshCw} onClick={reload}>
                Retry
              </Button>
            }
          />
        ) : (
          <p className="muted" role="status">
            Loading run…
          </p>
        )}
      </>
    )
  const warning = error && (
    <Notice tone="warning">
      Showing the last available revision. {error}{' '}
      <Button small onClick={reload}>
        Retry
      </Button>
    </Notice>
  )
  if (job)
    return (
      <>
        {warning}
        <JobDetail key={job.id} run={run} job={job} stale={stale} onUpdate={onUpdate} />
      </>
    )
  if (route.sub)
    return (
      <>
        {back}
        <PageHeader title="Job unavailable" />
        <Empty
          title="This run has no matching job"
          action={<Button onClick={() => navigate('runs', run.id)}>Show jobs</Button>}
        />
      </>
    )
  return (
    <>
      {back}
      <PageHeader
        title={'Run ' + shortId(run.id)}
        description={
          <div className="toolbar">
            <Status status={run.status} />
            {run.assessment.checks.some((check) => check.provisional) && (
              <Status status="warning" label="Provisional" />
            )}
            {scopeLabel(run.plan.scope)} · {timestamp(run.created_at)}
          </div>
        }
        actions={
          <>
            <Controls run={run} onUpdate={onUpdate} stale={stale} />
            <Button
              icon={ChartNoAxesCombined}
              variant="primary"
              onClick={() => navigate('results', run.id)}
            >
              Results
            </Button>
          </>
        }
      />
      <div className="stack">
        {warning}
        <Breakdown counts={run.assessment.counts} />
        <RunPlan run={run} />
        <div className="toolbar execution-tabs">
          <Button icon={ListChecks} aria-pressed={!logs} onClick={() => setLogs(false)}>
            Jobs
          </Button>
          <Button icon={Logs} aria-pressed={logs} onClick={() => setLogs(true)}>
            Run logs
          </Button>
          <Button icon={Grid2X2} variant="quiet" onClick={() => navigate('matrix', run.id)}>
            Frozen matrix
          </Button>
        </div>
        {logs ? <RunLogs run={run} /> : <Jobs run={run} filter={filter} setFilter={setFilter} />}
      </div>
    </>
  )
}

export function RunsPage() {
  const { target, route } = useWorkspace()
  const [filter, setFilter] = useState(emptyFilter)
  return route.id ? (
    <RunWorkspace key={target.id + '/' + route.id} id={route.id} />
  ) : (
    <History filter={filter} setFilter={setFilter} />
  )
}
