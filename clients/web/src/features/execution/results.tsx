import { useMemo, useState } from 'react'
import { ArrowRightLeft, ChartNoAxesCombined, Grid2X2, ListChecks, RefreshCw } from 'lucide-react'
import type { Run, RunSummary } from '../../generated'
import { displayReason } from '../../terms'
import { HistoryControl } from '../../shell/HistoryControl'
import {
  Button,
  Empty,
  Field,
  IconButton,
  Notice,
  PageHeader,
  Search,
  Status,
  shortId,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { markerLabels } from '../matrix/projection'
import { CalibrationPanel } from './CalibrationPanel'
import { changes, compareRuns, type ResultRow } from './comparison'
import { Decision, Expectation, ResultDrawer } from './inspector'
import { Output } from './output'
import { ReportTools } from './reports'
import { useRun } from './run-data'
import { Breakdown, Coverage, scopeLabel } from './summary'
import './results.css'

function SelectRun({ id, reference }: { id: string; reference?: string }) {
  const { runs, navigate } = useWorkspace()
  const options = (items: RunSummary[]) =>
    items.map((item) => (
      <option key={item.id} value={item.id}>
        {shortId(item.id)} · {scopeLabel(item.scope)} · {timestamp(item.created_at)}
      </option>
    ))
  return (
    <div className={reference ? 'execution-selectors comparing' : 'execution-selectors'}>
      <Field label="Run">
        <select
          value={id}
          onChange={(event) => {
            const next = event.target.value
            navigate('results', next, next === reference ? id : reference)
          }}
        >
          {!runs.some((item) => item.id === id) && <option value={id}>{shortId(id)}</option>}
          {options(runs)}
        </select>
      </Field>
      <Field label="Compare with">
        <select
          value={reference ?? ''}
          onChange={(event) => navigate('results', id, event.target.value || undefined)}
        >
          <option value="">No comparison</option>
          {reference && !runs.some((item) => item.id === reference) && (
            <option value={reference}>{shortId(reference)}</option>
          )}
          {options(runs.filter((item) => item.id !== id))}
        </select>
      </Field>
      {reference && (
        <IconButton
          label="Swap runs"
          icon={ArrowRightLeft}
          onClick={() => navigate('results', reference, id)}
        />
      )}
    </div>
  )
}

function ResultTable({ run, baseline }: { run: Run; baseline?: Run }) {
  const [query, setQuery] = useState('')
  const [state, setState] = useState('')
  const [change, setChange] = useState('')
  const [selected, setSelected] = useState('')
  const [limit, setLimit] = useState(50)
  const rows = useMemo(() => compareRuns(run, baseline), [run, baseline])
  const inspected = rows.find((row) => row.key === selected)
  const states = new Set(rows.map((row) => (row.current ?? row.prior)!.state))
  const provisional = rows.some((row) => (row.current ?? row.prior)!.provisional)
  const needle = query.trim().toLowerCase()
  const visible = rows.filter(({ current, prior, change: difference }) => {
    const result = (current ?? prior)!
    if (state && (state === 'provisional' ? !result.provisional : state !== result.state))
      return false
    if (change && (change === 'changed' ? difference === 'same' : difference !== change))
      return false
    return (
      !needle ||
      [current, prior].some(
        (item) =>
          item &&
          [
            item.fact.behavior,
            item.fact.action,
            item.label,
            item.config,
            item.fact.reason,
            item.fact.result?.reason,
            displayReason(item.fact.result?.reason || item.fact.reason),
            ...item.contributions.flatMap((link) => [
              link.assignment.case,
              link.job?.host,
              link.test?.name,
            ]),
          ].some((text) => text?.toLowerCase().includes(needle)),
      )
    )
  })
  const changed = baseline && rows.filter((row) => row.change !== 'same').length
  const clear = () => {
    setQuery('')
    setState('')
    setChange('')
    setLimit(50)
  }
  return (
    <>
      <div className="toolbar">
        <h2>Obligations</h2>
        <span className="muted small-text">
          {Math.min(limit, visible.length)} of {rows.length} shown
        </span>
        {baseline && (
          <span className="muted small-text">
            · {changed} changed since {shortId(baseline.id)}
          </span>
        )}
      </div>
      <div className="toolbar">
        <Search value={query} onChange={setQuery} placeholder="Search obligations…" />
        <select
          aria-label="Filter by result"
          value={state}
          onChange={(event) => setState(event.target.value)}
        >
          <option value="">All results</option>
          {Array.from(new Set([...states, state]))
            .filter((value) => value && value !== 'provisional')
            .map((value) => (
              <option key={value} value={value}>
                {markerLabels[value as keyof typeof markerLabels]}
              </option>
            ))}
          {(provisional || state === 'provisional') && (
            <option value="provisional">With provisional grades</option>
          )}
        </select>
        {baseline && (
          <select
            aria-label="Filter by change"
            value={change}
            onChange={(event) => setChange(event.target.value)}
          >
            <option value="">All comparisons</option>
            <option value="changed">Only changes</option>
            {Object.entries(changes).map(([key, label]) => (
              <option key={key} value={key}>
                {label}
              </option>
            ))}
          </select>
        )}
        {(query || state || change) && (
          <Button variant="quiet" onClick={clear}>
            Clear filters
          </Button>
        )}
      </div>
      {!visible.length ? (
        <Empty
          title={rows.length ? 'No matching obligations' : 'No planned obligations'}
          description={
            rows.length
              ? 'Try another result or search term.'
              : 'Review the frozen plan and its selection.'
          }
        />
      ) : (
        <div className="table-wrap">
          <table className="execution-table" aria-label="Obligation decisions">
            <thead>
              <tr>
                <th>Expected behavior and configuration</th>
                <th>Result</th>
                {baseline && <th>Baseline</th>}
                {baseline && <th>Change</th>}
                <th>Expectation</th>
                <th>Reason</th>
              </tr>
            </thead>
            <tbody>
              {visible.slice(0, limit).map((row) => (
                <DecisionRow
                  key={row.key}
                  row={row}
                  open={() => setSelected(row.key)}
                  comparing={!!baseline}
                />
              ))}
            </tbody>
          </table>
        </div>
      )}
      {visible.length > limit && (
        <Button onClick={() => setLimit(limit + 50)}>Show more obligations</Button>
      )}
      {inspected && (
        <ResultDrawer row={inspected} run={run} baseline={baseline} close={() => setSelected('')} />
      )}
    </>
  )
}

function DecisionRow({
  row,
  open,
  comparing,
}: {
  row: ResultRow
  open: () => void
  comparing: boolean
}) {
  const result = (row.current ?? row.prior)!
  const reason = displayReason(result.fact.result?.reason || result.fact.reason)
  return (
    <tr>
      <th scope="row">
        <button className="execution-link" onClick={open}>
          <span>{result.label}</span>
          <span className="small-text muted">{result.config}</span>
        </button>
      </th>
      <td>
        <Decision result={row.current} />
      </td>
      {comparing && (
        <td>
          <Decision result={row.prior} />
        </td>
      )}
      {row.change && (
        <td>
          <div>{changes[row.change]}</div>
          {row.differences.length > 0 && (
            <div className="small-text muted">{row.differences.join(' · ')}</div>
          )}
        </td>
      )}
      <td>
        <Expectation result={result} />
      </td>
      <td>
        <div className="execution-reason">
          <Output text={reason || '—'} />
        </div>
      </td>
    </tr>
  )
}

function Review({ id, reference }: { id: string; reference?: string }) {
  const { navigate } = useWorkspace()
  const { run, stale, error, reload } = useRun(id)
  const baseline = useRun(reference)
  return (
    <>
      <PageHeader
        title="Results"
        description={
          run && (
            <span className="toolbar">
              <Status status={run.status} />
              {run.assessment.checks.some((check) => check.provisional) && (
                <Status status="warning" label="Provisional" />
              )}
              {run.plan.source_revision || 'Unspecified source revision'} ·{' '}
              {run.finished_at
                ? 'Cutoff ' + timestamp(run.finished_at)
                : 'Open at revision ' + run.revision}
            </span>
          )
        }
        actions={
          run && (
            <>
              <Button icon={ListChecks} onClick={() => navigate('runs', id)}>
                Open run
              </Button>
              <ReportTools run={run} stale={stale} />
            </>
          )
        }
      />
      <div className="stack execution-results">
        <SelectRun id={id} reference={reference} />
        <HistoryControl />
        {error && (
          <Notice tone="warning">
            {error}{' '}
            <Button small icon={RefreshCw} onClick={reload}>
              Retry run
            </Button>
          </Notice>
        )}
        {baseline.error && (
          <Notice tone="warning">
            Baseline unavailable. {baseline.error}{' '}
            <Button small onClick={baseline.reload}>
              Retry baseline
            </Button>
          </Notice>
        )}
        {!run ? (
          !error && (
            <p role="status" className="muted">
              Loading assessment…
            </p>
          )
        ) : (
          <>
            <div className="execution-result-band">
              {run.assessment.coverage.selected > 0 && <Status status={run.assessment.verdict} />}
              <Breakdown counts={run.assessment.counts} />
              <Button icon={Grid2X2} variant="quiet" onClick={() => navigate('matrix', id)}>
                Frozen matrix
              </Button>
            </div>
            <Coverage run={run} />
            <CalibrationPanel key={run.assessment.digest} run={run} stale={stale} />
            {reference && !baseline.run && !baseline.error && (
              <p role="status" className="muted">
                Loading baseline…
              </p>
            )}
            <ResultTable key={baseline.run?.id ?? ''} run={run} baseline={baseline.run} />
          </>
        )}
      </div>
    </>
  )
}

export function ResultsPage() {
  const { route, runs, latestRun, navigate, target } = useWorkspace()
  const id = route.id ?? runs[0]?.id ?? latestRun?.id
  if (!id)
    return (
      <>
        <PageHeader title="Results" description={'Recorded decisions for ' + target.name} />
        <Empty
          icon={ChartNoAxesCombined}
          title="No results yet"
          description="Open Runs to plan the first test for this Target."
          action={
            <Button icon={ListChecks} onClick={() => navigate('runs')}>
              Open runs
            </Button>
          }
        />
      </>
    )
  return (
    <Review
      key={target.id + '/' + id}
      id={id}
      reference={route.sub !== id ? route.sub : undefined}
    />
  )
}
