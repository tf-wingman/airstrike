import { useState } from 'react'
import { ClipboardList, MessageSquare, Play, Plus } from 'lucide-react'
import type { Definition } from '../../generated'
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
import { readCaseLink } from './case-link'
import { CaseDetail } from './CaseDetail'
import { CaseEditor } from './CaseEditor'
import { newCase, requiresCheck } from './declarations'
import { readSelection } from './projection'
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

function CaseList() {
  const { snapshot, runs, navigate, canWrite, revision, launch, ask, stale } = useWorkspace()
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState('')
  const [limit, setLimit] = useState(50)
  const { cases } = snapshot.definition
  const latest = new Map<string, (typeof runs)[number]>()
  for (const run of runs) for (const key of run.cases) if (!latest.has(key)) latest.set(key, run)
  const rows = cases.filter((item) => {
    if (filter === 'enabled' && item.disabled) return false
    if (filter === 'disabled' && !item.disabled) return false
    if (filter === 'unmapped' && item.steps.some((step) => step.behaviors.length)) return false
    return search(
      query,
      item.name,
      item.key,
      item.description,
      item.tags.join(' '),
      ...item.steps.map((step) => [step.name, step.action, ...step.behaviors].join(' ')),
    )
  })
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
        title="Test cases"
        description={`Working revision ${revision} · ${count(cases.length, 'test case')}`}
        actions={
          <>
            <Button
              icon={MessageSquare}
              onClick={() => ask('Test cases · Working revision ' + revision)}
            >
              Ask in chat
            </Button>
            {!!cases.length && add}
          </>
        }
      />
      {reason && <p className="muted small-text">{reason}</p>}
      {!cases.length ? (
        <Empty
          icon={ClipboardList}
          title="No test cases yet"
          description="Connect matrix behaviors to a sequence of steps and checks."
          action={
            <>
              {add}
              <Button onClick={() => navigate('matrix')}>Open action matrix</Button>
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
              <option value="unmapped">No checks</option>
            </select>
            <span className="muted small-text">
              {rows.length} of {cases.length}
            </span>
          </div>
          {!rows.length ? (
            <Empty
              title="No matching cases"
              action={
                <Button
                  onClick={() => {
                    setQuery('')
                    setFilter('')
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : (
            <div className="table-wrap inventory-adaptive">
              <table aria-label="Test cases">
                <thead>
                  <tr>
                    <th>Test case</th>
                    <th className="inventory-secondary">Configuration</th>
                    <th className="inventory-secondary">Steps</th>
                    <th className="inventory-secondary">Checks</th>
                    <th className="inventory-secondary">Trials</th>
                    <th>Last selected</th>
                    <th>
                      <span className="sr-only">Actions</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {rows.slice(0, limit).map((item) => {
                    const last = latest.get(item.key)
                    const checks = item.steps.reduce((n, step) => n + step.behaviors.length, 0)
                    const scope = filterText(item.when)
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
                            {item.tags.join(' · ') || item.key}
                          </span>
                          <span className="inventory-caption inventory-compact">
                            {scope}
                            <br />
                            {count(item.steps.length, 'step')} · {count(checks, 'check')} ·{' '}
                            {count(item.trials || 1, 'trial')}
                          </span>
                          {item.disabled && <Status status="disabled" />}
                        </td>
                        <td className="inventory-secondary">{scope}</td>
                        <td className="inventory-secondary">{item.steps.length}</td>
                        <td className="inventory-secondary">
                          {checks || <Status status="warning" label="None" />}
                        </td>
                        <td className="inventory-secondary">{item.trials || 1}</td>
                        <td>
                          {last ? (
                            <button
                              className="inventory-link"
                              title={timestamp(last.created_at)}
                              onClick={() => navigate('cases', item.key, last.id)}
                            >
                              {timeAgo(last.created_at)}
                            </button>
                          ) : (
                            <span className="muted">Never</span>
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

export function CasesPage() {
  const { route, snapshot, navigate, notice } = useWorkspace()
  const creating = route.id === '~new'
  const link = readCaseLink(!route.id || creating ? undefined : route.sub)
  const frozen = link?.run
  const { run, error, stale, reload } = useRun(frozen)
  if (!link)
    return (
      <Empty
        title="Invalid case link"
        action={<Button onClick={() => navigate('cases')}>All test cases</Button>}
      />
    )
  if (!route.id || creating) {
    const draft = creating ? initial(snapshot.definition, route.sub) : null
    return (
      <>
        <CaseList />
        {creating &&
          (draft ? (
            <CaseEditor
              key={route.sub}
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
                Open action matrix
              </Button>
            </Notice>
          ))}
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
      {test ? (
        <CaseDetail
          key={JSON.stringify([test.key, run?.id, link.assignment])}
          test={test}
          run={run}
          assignment={link.assignment}
        />
      ) : frozen && !run && !error ? (
        <p role="status">Loading the frozen case…</p>
      ) : (
        <Empty
          title="Test case unavailable"
          description="Check the target and selected revision."
          action={<Button onClick={() => navigate('cases')}>All test cases</Button>}
        />
      )}
    </>
  )
}
