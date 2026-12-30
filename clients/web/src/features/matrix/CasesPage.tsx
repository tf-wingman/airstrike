import { useMemo, useState } from 'react'
import { ClipboardList, MessageSquare, Play, Plus } from 'lucide-react'
import type { Definition } from '../../generated'
import { HistoryControl } from '../../shell/HistoryControl'
import {
  Button,
  Empty,
  IconButton,
  Notice,
  PageHeader,
  Search,
  Status,
  timeAgo,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRun } from '../execution/run-data'
import { count, search } from '../resources/shared'
import { useCaseLinks } from './useCaseLinks'
import { readCaseFilter, readCaseLink, type CaseFilter } from './case-link'
import { CaseDetail } from './CaseDetail'
import { CaseEditor } from './CaseEditor'
import { newCase, requiresCheck } from './declarations'
import { configLabel, readSelection } from './projection'
import { filterText } from './Rules'
import './matrix.css'
import './cases.css'

function initial(definition: Definition, context?: string) {
  if (!context) {
    const value = newCase()
    if (definition.actions.length === 1) value.steps[0].action = definition.actions[0].key
    return value
  }
  const selection = readSelection(context)
  const behavior = definition.behaviors.find((item) => item.key === selection?.behavior)
  if (!behavior || !requiresCheck(behavior)) return null
  const value = newCase(behavior)
  for (const [key, selected] of Object.entries(selection?.configuration ?? {})) {
    const dimension = definition.dimensions.find((item) => item.key === key)
    if (
      !dimension?.values.includes(selected) ||
      (Object.hasOwn(behavior.when, key) && !behavior.when[key].includes(selected))
    )
      return null
    value.when = { ...value.when, [key]: [selected] }
  }
  return value
}

function CaseList({ scope }: { scope?: CaseFilter }) {
  const { snapshot, runs, hasOlderRuns, navigate, canWrite, revision, launch, ask, stale } =
    useWorkspace()
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState('')
  const [limit, setLimit] = useState(50)
  const { definition } = snapshot
  const { cases, matrices = [] } = definition
  const enabled = cases.filter((item) => !item.disabled).length
  const {
    lookup,
    loading: linking,
    error: linkError,
  } = useCaseLinks(definition, revision, scope?.matrix, '', !!scope?.configuration)
  const matches = useMemo(() => {
    if (!definition.matrices?.length) return new Map<string, ReturnType<typeof lookup>>()
    return new Map(cases.map((item) => [item.key, lookup(item, scope)]))
  }, [definition, cases, lookup, scope])
  const selected = matrices.find((matrix) => matrix.key === scope?.matrix)
  const context =
    scope &&
    [
      definition.actions.find((item) => item.key === scope.action)?.name || scope.action,
      definition.behaviors.find((item) => item.key === scope.behavior)?.name || scope.behavior,
      scope.configuration && configLabel(scope.configuration),
    ]
      .filter(Boolean)
      .join(' · ')
  function changeMatrix(matrix: string) {
    setLimit(50)
    navigate('cases', undefined, matrix ? JSON.stringify({ matrix }) : undefined)
  }
  const latest = new Map<string, (typeof runs)[number]>()
  for (const run of runs) for (const key of run.cases) if (!latest.has(key)) latest.set(key, run)
  const rows = cases
    .filter((item) => {
      if (scope && !matches.get(item.key)?.length) return false
      if (filter === 'enabled' && item.disabled) return false
      if (filter === 'disabled' && !item.disabled) return false
      if (filter === 'unmapped' && item.steps.some((step) => step.behaviors.length)) return false
      return search(
        query,
        item.name,
        item.key,
        item.description,
        item.tags.join(' '),
        ...(matches.get(item.key) ?? []).map(({ matrix }) => matrix.name || matrix.key),
        ...item.steps.map((step) => [step.name, step.action, ...step.behaviors].join(' ')),
      )
    })
    .sort((a, b) => Number(a.disabled) - Number(b.disabled))
  const reason = stale
    ? 'Reconnect to make changes.'
    : !canWrite
      ? 'Operator access is required on an active target.'
      : ''
  const add = (
    <Button
      icon={Plus}
      variant="primary"
      disabled={!canWrite}
      title={reason || undefined}
      onClick={() => navigate('cases', '~new')}
    >
      Add test case
    </Button>
  )
  return (
    <>
      <PageHeader
        title="Test Cases"
        description={`Working revision ${revision} · ${enabled} enabled · ${cases.length - enabled} disabled`}
        actions={
          <>
            <Button
              icon={MessageSquare}
              onClick={() => ask('Test Cases · Working revision ' + revision)}
            >
              Ask in chat
            </Button>
            {!!cases.length && add}
          </>
        }
      />
      {linkError && <Notice tone="warning">Matrix links unavailable. {linkError}</Notice>}
      {reason && <p className="muted small-text">{reason}</p>}
      {!cases.length ? (
        <Empty
          icon={ClipboardList}
          title="No test cases yet"
          description="Add a scenario with executable steps to check the requirements in a Spec Matrix."
          action={
            <>
              {add}
              <Button onClick={() => navigate('matrix')}>Open Spec Matrices</Button>
            </>
          }
        />
      ) : (
        <div className="inventory-view case-list">
          <div className="toolbar">
            <Search
              value={query}
              placeholder="Filter cases, steps or tags…"
              onChange={(value) => {
                setQuery(value)
                setLimit(50)
              }}
            />
            {!!matrices.length && (
              <select
                aria-label="Filter by Spec Matrix"
                value={scope?.matrix ?? ''}
                onChange={(e) => changeMatrix(e.target.value)}
              >
                <option value="">All matrices</option>
                {matrices.map((matrix) => (
                  <option key={matrix.key} value={matrix.key}>
                    {matrix.name || matrix.key}
                  </option>
                ))}
              </select>
            )}
            <select
              aria-label="Filter cases"
              value={filter}
              onChange={(e) => {
                setFilter(e.target.value)
                setLimit(50)
              }}
            >
              <option value="">All cases</option>
              <option value="enabled">Enabled</option>
              <option value="disabled">Disabled</option>
              <option value="unmapped">No assertions</option>
            </select>
            <span className="muted small-text">
              {rows.length} of {cases.length}
            </span>
            <HistoryControl />
          </div>
          {selected && context && (
            <div className="toolbar case-scope">
              <button
                className="inventory-link"
                onClick={() => navigate('matrix', undefined, JSON.stringify(scope))}
              >
                {context}
              </button>
              <Button small variant="quiet" onClick={() => changeMatrix(selected.key)}>
                All cases in this matrix
              </Button>
            </div>
          )}
          {!rows.length && scope && (linking || linkError) ? (
            <p className="muted">
              {linking
                ? 'Finding linked cases…'
                : 'Cannot filter by matrix while links are unavailable.'}
            </p>
          ) : !rows.length ? (
            <Empty
              title="No matching cases"
              action={
                <Button
                  onClick={() => {
                    setQuery('')
                    setFilter('')
                    if (scope) changeMatrix('')
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : (
            <div className="table-wrap inventory-adaptive">
              <table aria-label="Test Cases">
                <thead>
                  <tr>
                    <th>Test case</th>
                    <th className="case-scope-column">
                      {matrices.length ? 'Spec Matrix' : 'Configuration'}
                    </th>
                    <th className="case-last-run">Last selected</th>
                    <th>
                      <span className="sr-only">Actions</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {rows.slice(0, limit).map((item) => {
                    const last = latest.get(item.key)
                    const checks = item.steps.reduce((n, step) => n + step.behaviors.length, 0)
                    const links = matches.get(item.key) ?? []
                    const blocked =
                      reason || (item.disabled ? 'Enable this case to start a run.' : '')
                    return (
                      <tr key={item.key}>
                        <td className="inventory-name">
                          <button
                            className="inventory-link"
                            onClick={() => navigate('cases', item.key)}
                          >
                            {item.name || item.key}
                          </button>
                          <span className="inventory-caption">
                            {count(item.steps.length, 'step')} · {count(checks, 'assertion')} ·{' '}
                            {count(item.trials || 1, 'trial')}
                          </span>
                          {item.disabled && <Status status="disabled" />}
                        </td>
                        <td className="case-scope-column">
                          {!matrices.length ? (
                            filterText(item.when)
                          ) : links.length ? (
                            links.map(({ matrix }) => (
                              <button
                                className="inventory-link case-matrix-link"
                                key={matrix.key}
                                onClick={() =>
                                  navigate(
                                    'matrix',
                                    undefined,
                                    JSON.stringify(scope ?? { matrix: matrix.key }),
                                  )
                                }
                              >
                                {matrix.name || matrix.key}
                              </button>
                            ))
                          ) : (
                            <span className="muted">
                              {linking ? 'Loading…' : linkError ? 'Unavailable' : 'Unlinked'}
                            </span>
                          )}
                        </td>
                        <td className="case-last-run">
                          {last ? (
                            <button
                              className="inventory-link"
                              title={timestamp(last.created_at)}
                              onClick={() => navigate('cases', item.key, last.id)}
                            >
                              {timeAgo(last.created_at)}
                            </button>
                          ) : (
                            <span className="muted">
                              {hasOlderRuns ? 'No recent run' : 'Never'}
                            </span>
                          )}
                        </td>
                        <td>
                          <IconButton
                            icon={Play}
                            label={`Start run for ${item.name || item.key}`}
                            title={blocked || 'Start run'}
                            disabled={!!blocked}
                            onClick={() => launch({ case_id: item.key })}
                          />
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            </div>
          )}
          {rows.length > limit && (
            <Button small onClick={() => setLimit(limit + 50)}>
              Show more cases
            </Button>
          )}
        </div>
      )}
    </>
  )
}

function NewCase() {
  const { route, snapshot, navigate, notice } = useWorkspace()
  const [draft] = useState(() => initial(snapshot.definition, route.sub))
  return draft ? (
    <CaseEditor
      creating
      value={draft}
      onClose={() => navigate('cases')}
      onSaved={(item) => {
        notice('Test case added.')
        navigate('cases', item?.key)
      }}
    />
  ) : (
    <Notice tone="warning">
      This selection is no longer available.{' '}
      <Button small onClick={() => navigate('matrix')}>
        Open Spec Matrices
      </Button>
    </Notice>
  )
}

export function CasesPage() {
  const { route, snapshot, navigate } = useWorkspace()
  const creating = route.id === '~new'
  const scope = useMemo(
    () => (!route.id && route.sub ? readCaseFilter(route.sub) : undefined),
    [route.id, route.sub],
  )
  const link = readCaseLink(!route.id || creating ? undefined : route.sub)
  const frozen = link?.run
  const { run, error, stale, reload } = useRun(frozen)
  if (
    !link ||
    scope === null ||
    (scope && !snapshot.definition.matrices?.some((item) => item.key === scope.matrix))
  )
    return (
      <Empty
        title="Invalid case link"
        action={<Button onClick={() => navigate('cases')}>All test cases</Button>}
      />
    )
  if (!route.id || creating) {
    return (
      <>
        <CaseList scope={scope} />
        {creating && <NewCase key={route.sub} />}
      </>
    )
  }
  const definition = frozen ? run?.plan.definition : snapshot.definition
  const test = definition?.cases.find((item) => item.key === route.id)
  return (
    <>
      {error && (
        <Notice tone="danger">
          {error}{' '}
          <Button small onClick={reload}>
            Try again
          </Button>
        </Notice>
      )}
      {run && stale && <Notice tone="warning">Showing the last available run data.</Notice>}
      {frozen && !run && !error ? (
        <p role="status">Loading the frozen case…</p>
      ) : (
        <CaseDetail
          key={JSON.stringify([route.id, route.sub])}
          test={test}
          run={run}
          assignment={link.assignment}
        />
      )}
    </>
  )
}
