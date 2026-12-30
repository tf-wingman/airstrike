import { useMemo, useState } from 'react'
import { ArrowLeft, Copy, Pencil, Play, ScrollText } from 'lucide-react'
import type { Definition, Run, RunSummary, TestCase } from '../../generated'
import { displayReason } from '../../terms'
import { HistoryControl } from '../../shell/HistoryControl'
import {
  Button,
  Empty,
  Notice,
  PageHeader,
  Status,
  duration,
  humanize,
  shortId,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from '../agents/AskInChat'
import { Check, RunLogs } from '../execution/evidence'
import { Output } from '../execution/output'
import { activeSteps } from '../execution/steps'
import { scopeLabel } from '../execution/summary'
import { count } from '../resources/shared'
import { caseLink, caseMatrixIndex, commandFor, type CaseMatrix } from './case-link'
import { useCaseLinks } from './useCaseLinks'
import { CaseEditor } from './CaseEditor'
import { CommandRoutes } from './CommandRoutes'
import { configLabel } from './projection'
import { filterText } from './Rules'
import { expected } from './RuleEditor'
import { taskNames } from './TaskFields'

function MatrixLinks({
  links,
  run,
  behavior,
  label,
}: {
  links: CaseMatrix[]
  run?: Run
  behavior?: string
  label?: string
}) {
  const { navigate } = useWorkspace()
  const matches = behavior ? links.filter(({ checks }) => checks.has(behavior)) : links
  return (
    <span className="toolbar case-references">
      {label && matches.length !== 1 && <span>{label}</span>}
      {matches.map(({ matrix, checks }) => {
        const name = matrix.name || matrix.key
        const configuration = behavior ? checks.get(behavior) : undefined
        const link = JSON.stringify({ matrix: matrix.key, behavior, configuration })
        return (
          <button
            key={matrix.key}
            className="inventory-link"
            title={configuration ? name + ' · ' + configLabel(configuration) : name}
            onClick={() => navigate('matrix', run?.id, link)}
          >
            {label && matches.length === 1 ? label : name}
          </button>
        )
      })}
      {label && !matches.length && <span className="muted small-text">Unlinked</span>}
    </span>
  )
}

function DefinitionView({
  linkStatus,
  test,
  definition,
  run,
  links,
}: {
  test: TestCase
  definition: Definition
  run?: Run
  links: CaseMatrix[]
  linkStatus?: string
}) {
  const { navigate } = useWorkspace()
  const actions = new Map(definition.actions.map((item) => [item.key, item]))
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  const trials = test.trials || 1
  return (
    <div className="stack inventory-detail">
      {test.description && <p>{test.description}</p>}
      {!!definition.matrices?.length && (
        <div className="toolbar">
          <span className="muted">{links.length > 1 ? 'Spec Matrices' : 'Spec Matrix'}</span>
          {links.length ? (
            <MatrixLinks links={links} run={run} />
          ) : (
            (linkStatus ?? 'No linked configurations')
          )}
        </div>
      )}
      <details>
        <summary>Configuration and resources</summary>
        <dl className="inventory-facts">
          <dt>Origin</dt>
          <dd>
            {humanize(test.origin)}
            {test.source && ' · ' + test.source}
          </dd>
          <dt>Configuration</dt>
          <dd>{filterText(test.when)}</dd>
          <dt>Hosts</dt>
          <dd>
            {test.hosts.join(', ') || 'Any eligible host'}
            {test.exclusive && ' · Exclusive host and claimed resources'}
          </dd>
          {!!Object.keys(test.labels).length && (
            <>
              <dt>Required capabilities</dt>
              <dd>{configLabel(test.labels)}</dd>
            </>
          )}
          {!!Object.keys(test.claims).length && (
            <>
              <dt>Claims</dt>
              <dd>
                {Object.entries(test.claims)
                  .map(([key, value]) => key + ' × ' + value)
                  .join(' · ')}
              </dd>
            </>
          )}
          {test.build && (
            <>
              <dt>Build</dt>
              <dd>
                <code>{test.build}</code>
              </dd>
            </>
          )}
          {test.fixture && (
            <>
              <dt>Fixture</dt>
              <dd>
                <code>{test.fixture}</code>
              </dd>
            </>
          )}
          {!!test.requires.length && (
            <>
              <dt>Requires</dt>
              <dd className="toolbar">
                {test.requires.map((key) => (
                  <button
                    className="inventory-link"
                    key={key}
                    onClick={() => navigate('cases', key, run?.id)}
                  >
                    {key}
                  </button>
                ))}
              </dd>
            </>
          )}
          <dt>Pass threshold</dt>
          <dd>
            {test.min_pass || trials} of {count(trials, 'trial')}
            {test.min_pass > 0 &&
              test.min_pass < trials &&
              test.steps.some((step) =>
                step.behaviors.some((key) => behaviors.get(key)?.critical),
              ) &&
              ' · Critical expected behaviors require every trial'}
          </dd>
          {!!test.tags.length && (
            <>
              <dt>Tags</dt>
              <dd>{test.tags.join(' · ')}</dd>
            </>
          )}
        </dl>
      </details>
      <h2>
        Steps <span className="inventory-count">{test.steps.length}</span>
      </h2>
      {test.steps.map((step, i) => {
        const action = actions.get(step.action)
        const rules = step.behaviors.flatMap((key) => {
          const item = behaviors.get(key)
          return item?.description ? [item] : []
        })
        return (
          <section key={step.key}>
            <div className="toolbar">
              <h3>
                {i + 1}. {step.name || action?.name || step.key}
              </h3>
              <span className="muted small-text">
                {taskNames[step.task.kind]} ·{' '}
                <code>{step.task.kind === 'command' ? step.task.command : step.key}</code>
              </span>
            </div>
            <div className="muted">
              Operation {action?.name || step.action} · Timeout {duration(step.timeout_ms || 30000)}{' '}
              · {step.parser || 'Default parser'}
            </div>
            {action?.precondition && <p>{action.precondition}</p>}
            {!!step.requires.length && <span>Requires {step.requires.join(', ')}</span>}
            {step.task.kind === 'command_map' && (
              <details>
                <summary>{count(step.task.routes.length, 'command route')}</summary>
                <CommandRoutes routes={step.task.routes} />
              </details>
            )}
            {step.behaviors.map((key) => {
              const item = behaviors.get(key)
              return (
                <div
                  className={item?.description ? 'inventory-line case-check' : 'inventory-line'}
                  key={key}
                >
                  {definition.matrices?.length ? (
                    linkStatus ? (
                      item?.name || key
                    ) : (
                      <MatrixLinks
                        links={links}
                        run={run}
                        behavior={key}
                        label={item?.name || key}
                      />
                    )
                  ) : (
                    <button
                      className="inventory-link"
                      onClick={() => navigate('matrix', run?.id, key)}
                    >
                      {item?.name || key}
                    </button>
                  )}
                  {item?.description && <span>{item.description}</span>}
                  {item && (
                    <span className="muted">
                      {humanize(item.expectation)}
                      {!item.description && ' · ' + expected(item)}
                      {item.critical && ' · Critical'}
                    </span>
                  )}
                </div>
              )
            })}
            <details>
              <summary>{rules.length ? 'Task inputs and assertion rules' : 'Task inputs'}</summary>
              {rules.map((item) => (
                <div key={item.key} className="inventory-line">
                  <span>{item.name || item.key}</span>
                  <code>{expected(item)}</code>
                </div>
              ))}
              <pre>
                <Output text={JSON.stringify(step.task, null, 2)} />
              </pre>
            </details>
          </section>
        )
      })}
    </div>
  )
}

function comparedInputs(test: TestCase, definition: Definition) {
  const actions = new Set(test.steps.map((step) => step.action))
  const behaviors = new Set(test.steps.flatMap((step) => step.behaviors))
  return {
    ...test,
    actions: definition.actions.filter((item) => actions.has(item.key)),
    behaviors: definition.behaviors.filter((item) => behaviors.has(item.key)),
  }
}

const comparedLabels: Partial<Record<keyof ReturnType<typeof comparedInputs>, string>> = {
  actions: 'Operations',
  behaviors: 'Expected behaviors',
  labels: 'Required capabilities',
}

function Compare({ test, run }: { test: TestCase; run: Run }) {
  const { snapshot, revision } = useWorkspace()
  const current = snapshot.definition.cases.find((item) => item.key === test.key)
  if (!current)
    return (
      <Notice>
        This case is absent from the working revision. The frozen definition is still available.
      </Notice>
    )
  const old = comparedInputs(test, run.plan.definition)
  const next = comparedInputs(current, snapshot.definition)
  const fields = (Object.keys(old) as Array<keyof typeof old>).filter(
    (key) => JSON.stringify(old[key]) !== JSON.stringify(next[key]),
  )
  if (!fields.length)
    return (
      <Notice>
        The case, operations and expected behaviors match working revision {revision}.
      </Notice>
    )
  return (
    <div className="stack">
      <h3>{count(fields.length, 'changed field')}</h3>
      {fields.map((key) => (
        <details key={key}>
          <summary>{comparedLabels[key] ?? humanize(key)}</summary>
          <div className="case-diff">
            <div>
              Frozen revision {run.plan.revision}
              <pre>
                <Output text={JSON.stringify(old[key], null, 2)} />
              </pre>
            </div>
            <div>
              Working revision {revision}
              <pre>
                <Output text={JSON.stringify(next[key], null, 2)} />
              </pre>
            </div>
          </div>
        </details>
      ))}
    </div>
  )
}

function Execution({ test, run, selected }: { test: TestCase; run: Run; selected?: string }) {
  const { navigate } = useWorkspace()
  const [logs, setLogs] = useState(false)
  const [limit, setLimit] = useState(12)
  const jobs = new Map(run.jobs.map((job) => [job.assignment_key, job]))
  const assignments = run.plan.assignments.filter((item) => item.case === test.key)
  const assignment = selected ? assignments.find((item) => item.key === selected) : assignments[0]
  const links = useMemo(
    () =>
      assignment
        ? caseMatrixIndex(run.plan.definition)(test, {
            matrix: run.plan.scope.matrix,
            configuration: assignment.config,
            requiredOnly: true,
          })
        : [],
    [assignment, run.plan.definition, test],
  )
  if (!assignment && selected)
    return (
      <Notice tone="warning">
        This assignment is unavailable for this case.{' '}
        <Button small onClick={() => navigate('cases', test.key, run.id)}>
          Show configurations
        </Button>
      </Notice>
    )
  if (!assignment)
    return (
      <Notice>This case was present in the frozen definition and outside the run selection.</Notice>
    )
  const job = jobs.get(assignment.key)
  const checks = run.assessment.checks.filter((item) => item.assignment_key === assignment.key)
  const planned = activeSteps(test, assignment)
  const selectedSteps = new Set(planned.map((step) => step.key))
  return (
    <div className="stack">
      <div className="toolbar">
        <select
          aria-label="Case configuration and host"
          className="case-assignment"
          value={assignment.key}
          onChange={(e) => {
            const next = assignments.find((item) => item.key === e.target.value)
            if (next) navigate('cases', test.key, caseLink(run, next))
          }}
        >
          {assignments.map((item) => {
            const host = jobs.get(item.key)?.host
            const { host: requested, ...dimensions } = item.config
            return (
              <option key={item.key} value={item.key}>
                {host || 'Unassigned'}
                {requested && requested !== host && ' · host=' + requested}
                {!!Object.keys(dimensions).length && ' · ' + configLabel(dimensions)}
              </option>
            )
          })}
        </select>
        {job && (
          <>
            <Status status={job.status} />
            <Button onClick={() => navigate('runs', run.id, job.id)}>Open job</Button>
            <Button icon={ScrollText} aria-expanded={logs} onClick={() => setLogs(!logs)}>
              {logs ? 'Hide logs' : 'View logs'}
            </Button>
          </>
        )}
      </div>
      {(job?.reason || assignment.blocked) && (
        <Notice tone="warning">
          <Output text={job?.reason || displayReason(assignment.blocked)} />
        </Notice>
      )}
      {!job && <Notice tone="warning">No job record is available for this assignment.</Notice>}
      {planned.map(({ key, task }) =>
        task.kind === 'command_map' ? (
          <div className="toolbar small-text" key={key}>
            <span className="muted">Planned command · {key}</span>
            <code>{commandFor(task.routes, assignment.config) ?? 'No unique command route'}</code>
          </div>
        ) : null,
      )}
      {selectedSteps.size < test.steps.length && (
        <details>
          <summary>
            {selectedSteps.size} of {count(test.steps.length, 'step')} planned for this
            configuration
          </summary>
          <p className="muted small-text">
            The plan omits steps that no selected assertion or prerequisite needs.
          </p>
          <ol>
            {test.steps.map((step) => (
              <li key={step.key}>
                {step.name || step.key} · {taskNames[step.task.kind]} ·{' '}
                {selectedSteps.has(step.key) ? 'Planned' : 'Omitted'}
              </li>
            ))}
          </ol>
        </details>
      )}
      {job && logs && <RunLogs run={run} job={job} />}
      <h3>
        Assertions <span className="inventory-count">{checks.length}</span>
      </h3>
      {!checks.length && <p className="muted">No assertion results have been recorded.</p>}
      {checks.slice(0, limit).map((result, index) => (
        <div key={assignment.key + result.key + result.trial_id + index}>
          <div className="toolbar small-text muted">
            Step {result.step} · Trial{' '}
            {job?.trials.find((trial) => trial.id === result.trial_id)?.ordinal ??
              shortId(result.trial_id)}
            {!!links.length && <MatrixLinks links={links} run={run} behavior={result.behavior} />}
          </div>
          <Check result={result} run={run} job={job} />
        </div>
      ))}
      {checks.length > limit && (
        <Button onClick={() => setLimit(limit + 12)}>Show more assertions</Button>
      )}
    </div>
  )
}

type Detail = { test: TestCase; run?: Run; assignment?: string }
type Draft = { value: TestCase; creating?: boolean }

// A refresh may remove this case while a save or another edit is pending.
// Keep the editor mounted so it can finish or expose the stale draft.
export function CaseDetail({ test, run, assignment }: Partial<Detail>) {
  const { notice, navigate } = useWorkspace()
  const [editing, setEditing] = useState<Draft>()
  return (
    <>
      {test ? (
        <CaseView test={test} run={run} assignment={assignment} edit={setEditing} />
      ) : (
        <Empty
          title="Test case unavailable"
          description="Check the target and selected revision."
          action={<Button onClick={() => navigate('cases')}>All test cases</Button>}
        />
      )}
      {editing && (
        <CaseEditor
          {...editing}
          onClose={() => setEditing(undefined)}
          onSaved={(item) => {
            setEditing(undefined)
            notice(item ? 'Test case saved.' : 'Test case removed.')
            if (!item || editing.creating) navigate('cases', item?.key)
          }}
        />
      )}
    </>
  )
}

type HistoryRow = Pick<
  RunSummary,
  'id' | 'scope' | 'status' | 'created_at' | 'source_revision' | 'hosts'
> & { direct?: boolean }

function caseHistory(key: string, runs: RunSummary[], run?: Run) {
  const history: HistoryRow[] = runs.filter((item) => item.cases.includes(key))
  // A link can point further back than loaded history. Show the frozen
  // assignment once, and let the chronological row replace it when loaded.
  if (
    run &&
    !history.some((item) => item.id === run.id) &&
    run.plan.assignments.some((assignment) => assignment.case === key)
  ) {
    const hosts = run.jobs.flatMap((job) => [job.host, job.build_host]).filter(Boolean)
    history.push({
      id: run.id,
      created_at: run.created_at,
      status: run.status,
      scope: run.plan.scope,
      source_revision: run.plan.source_revision,
      hosts: [...new Set(hosts)].sort(),
      direct: true,
    })
  }
  return history
}

function CaseView({ test, run, assignment, edit }: Detail & { edit: (value: Draft) => void }) {
  const { runs, hasOlderRuns, navigate, launch, canWrite, revision, snapshot, stale } =
    useWorkspace()
  const definition = run?.plan.definition ?? snapshot.definition
  const {
    lookup,
    loading: linking,
    error: linkError,
  } = useCaseLinks(definition, run?.plan.revision ?? revision, '', test.key)
  const links = useMemo(() => lookup(test), [lookup, test])
  const assigned = run?.plan.assignments.find(
    (item) => item.case === test.key && (!assignment || item.key === assignment),
  )
  const [view, setView] = useState(assigned || assignment ? 'Execution' : 'Definition')
  const job =
    view === 'Execution' && assigned
      ? run?.jobs.find((item) => item.assignment_key === assigned.key)
      : undefined
  const history = caseHistory(test.key, runs, run)
  const reason = stale
    ? 'Reconnect to make changes.'
    : !canWrite
      ? 'Operator access is required on an active target.'
      : ''
  const blocked = reason || (test.disabled ? 'Enable this case to start a run.' : '')
  function duplicate() {
    let copyKey = test.key.slice(0, 55) + '-copy'
    const keys = new Set(snapshot.definition.cases.map((item) => item.key))
    for (let n = 2; keys.has(copyKey); n++) copyKey = test.key.slice(0, 53) + '-copy-' + n
    edit({
      creating: true,
      value: { ...test, key: copyKey, name: test.name + ' copy', origin: 'manual' },
    })
  }
  const source = run
    ? `Run ${shortId(run.id)} · Frozen revision ${run.plan.revision} · ${run.plan.source_revision}`
    : `Working revision ${revision}`
  return (
    <>
      <Button variant="quiet" small icon={ArrowLeft} onClick={() => navigate('cases')}>
        Test Cases
      </Button>
      <PageHeader
        title={test.name || test.key}
        description={source + ' · ' + test.key + (test.disabled ? ' · Disabled' : '')}
        actions={
          <>
            <AskInChat
              focus={{
                page: 'cases',
                kind: 'case',
                key: test.key,
                enabled: !test.disabled,
                run_id: run?.id,
                job_id: job?.id,
              }}
            />
            {run ? (
              <>
                <Button
                  onClick={() =>
                    navigate(
                      'matrix',
                      run.id,
                      links.length === 1
                        ? JSON.stringify({ matrix: links[0].matrix.key })
                        : undefined,
                    )
                  }
                >
                  Frozen matrix
                </Button>
                {snapshot.definition.cases.some((item) => item.key === test.key) && (
                  <Button onClick={() => navigate('cases', test.key)}>Working case</Button>
                )}
              </>
            ) : (
              <>
                <Button
                  icon={Copy}
                  disabled={!canWrite}
                  title={reason || undefined}
                  onClick={duplicate}
                >
                  Duplicate
                </Button>
                <Button
                  icon={Pencil}
                  disabled={!canWrite}
                  title={reason || undefined}
                  onClick={() => edit({ value: test })}
                >
                  Edit
                </Button>
                <Button
                  variant="primary"
                  icon={Play}
                  disabled={!!blocked}
                  title={blocked || undefined}
                  onClick={() => launch({ case_id: test.key })}
                >
                  Start run
                </Button>
              </>
            )}
          </>
        }
      />
      <div className="stack case-detail">
        {!run && blocked && <p className="muted small-text">{blocked}</p>}
        {run && !assigned && !assignment && (
          <p className="muted small-text">This case had no jobs in this run.</p>
        )}
        <nav className="matrix-tabs" aria-label="Case views">
          {[
            ...(run && (assigned || assignment) ? ['Execution'] : []),
            'Definition',
            'History',
            ...(run ? ['Compare'] : []),
          ].map((label) => (
            <button
              type="button"
              key={label}
              aria-pressed={view === label}
              onClick={() => setView(label)}
            >
              {label}{' '}
              {label === 'History' && (
                <span className="inventory-count">
                  {history.length}
                  {hasOlderRuns && ' shown'}
                </span>
              )}
            </button>
          ))}
        </nav>
        {view === 'Execution' && run && <Execution test={test} run={run} selected={assignment} />}
        {view === 'Definition' && (
          <>
            {linkError && <Notice tone="warning">Matrix links unavailable. {linkError}</Notice>}
            <DefinitionView
              test={test}
              definition={definition}
              links={links}
              run={run}
              linkStatus={
                linking
                  ? 'Finding linked configurations…'
                  : linkError
                    ? 'Links unavailable'
                    : undefined
              }
            />
          </>
        )}
        {view === 'Compare' && run && <Compare test={test} run={run} />}
        {view === 'History' && <HistoryControl />}
        {view === 'History' &&
          (!history.length ? (
            <Empty
              title={hasOlderRuns ? 'No recent run for this case' : 'No runs for this case'}
              description={
                hasOlderRuns
                  ? 'Load older runs to look further back.'
                  : 'Start a run to freeze the case and collect its assertion results.'
              }
            />
          ) : (
            <div className="table-wrap">
              <table aria-label="Runs containing this case">
                <thead>
                  <tr>
                    <th>Run</th>
                    <th>Scope</th>
                    <th>Source revision</th>
                    <th>Run hosts</th>
                    <th>Run state</th>
                  </tr>
                </thead>
                <tbody>
                  {history.map((item) => (
                    <tr key={item.id}>
                      <td>
                        <button
                          className="inventory-link"
                          onClick={() =>
                            item.id === run?.id
                              ? setView('Execution')
                              : navigate('cases', test.key, item.id)
                          }
                        >
                          {shortId(item.id)}
                          <span className="inventory-caption">{timestamp(item.created_at)}</span>
                          {item.direct && (
                            <span className="inventory-caption">Opened directly</span>
                          )}
                        </button>
                      </td>
                      <td>{scopeLabel(item.scope)}</td>
                      <td>{item.source_revision || '—'}</td>
                      <td>{item.hosts.join(', ') || '—'}</td>
                      <td>
                        <Status status={item.status} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ))}
      </div>
    </>
  )
}
