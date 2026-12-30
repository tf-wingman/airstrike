import './inspector.css'
import { useMemo, useState, type ReactNode } from 'react'
import { MessageSquare, Pencil, Plus, ScrollText } from 'lucide-react'
import type {
  Assignment,
  Behavior,
  CellIntent,
  CheckResult,
  Job,
  Labels,
  Matcher,
  Plan,
  PlannedCheck,
  Run,
  SpecMatrix,
  Step,
  TestCase,
} from '../../generated'
import { displayReason } from '../../terms'
import { useChatDock } from '../../shell/chatDock'
import { Button, Drawer, Empty, Notice, Status, humanize, shortId } from '../../ui'
import { useWorkspace } from '../../workspace'
import { RunLogs } from '../execution/evidence'
import { displayOutput, observedValue } from '../execution/output'
import { count } from '../resources/shared'
import { caseLink, commandFor, matchesCase, matchesFilters } from './case-link'
import { matrixSelection } from './chatSelection'
import { resolveCell } from './links'
import { actionIncludes, rowKey } from './sheet'
import { newBehavior, requiresCheck } from './declarations'
import { disabledCaseLookup } from './disabled'
import { Light } from './Grid'
import { expected, type RuleEdit } from './RuleEditor'
import {
  configLabel,
  matchingFacts,
  stateOf,
  summarize,
  type Fact,
  type Selection,
} from './projection'

type Evidence = { assignment: Assignment; check: PlannedCheck; job?: Job; results: CheckResult[] }

// Assignments only contain runnable cases. Preserve the distinction between
// a missing implementation and an implementation that is intentionally idle.
function casesByBehavior(cases: TestCase[]) {
  const index = new Map<string, TestCase[]>()
  for (const test of cases) {
    for (const key of new Set(test.steps.flatMap((step) => step.behaviors))) {
      const entries = index.get(key) ?? []
      entries.push(test)
      index.set(key, entries)
    }
  }
  return index
}

function CommandBinding({ step, config }: { step: Step; config: Labels }) {
  const { task } = step
  if (task.kind !== 'command_map' && task.kind !== 'command') return null
  const command = task.kind === 'command' ? task.command : commandFor(task.routes, config)
  return (
    <div className="muted small-text">
      Command · <code>{command ?? 'No unique command route'}</code>
    </div>
  )
}

function CaseReferences({
  cases,
  run,
  config,
  behavior,
}: {
  cases: TestCase[]
  run?: Run
  config: Labels
  behavior: string
}) {
  const { navigate } = useWorkspace()
  const [limit, setLimit] = useState(5)
  if (!cases.length) return null
  return (
    <div className="matrix-case-references">
      <h4>Linked test cases</h4>
      {cases.slice(0, limit).map((test) => (
        <div className="inventory-line" key={test.key}>
          <div>
            <button
              type="button"
              className="inventory-link"
              onClick={() => navigate('cases', test.key, run?.id)}
            >
              {test.name || test.key}
            </button>
            {test.steps.map((step) =>
              step.behaviors.includes(behavior) ? (
                <CommandBinding key={step.key} step={step} config={config} />
              ) : null,
            )}
          </div>
          {test.disabled ? <Status status="disabled" /> : <span className="muted">Enabled</span>}
        </div>
      ))}
      {cases.length > limit && (
        <Button small onClick={() => setLimit(limit + 10)}>
          Show more cases
        </Button>
      )}
      {cases.some((test) => test.disabled) && (
        <p className="small-text muted">Disabled cases supply no assertions to this plan.</p>
      )}
    </div>
  )
}

// An authored requirement can be inspected before planning succeeds.
type Inspectable = Pick<Plan, 'definition' | 'revision'> &
  Partial<Pick<Plan, 'assignments' | 'scope' | 'truncated'>>
function checkIndex(plan: Inspectable, run?: Run) {
  const jobs = new Map(run?.jobs.map((job) => [job.assignment_key, job]))
  const results = new Map<string, CheckResult[]>()
  for (const result of run?.assessment.checks ?? []) {
    const id = result.key
    const entries = results.get(id) ?? []
    entries.push(result)
    results.set(id, entries)
  }
  const index = new Map<string, Evidence[]>()
  for (const assignment of plan.assignments ?? []) {
    const job = jobs.get(assignment.key)
    for (const check of assignment.checks) {
      const entries = index.get(check.obligation) ?? []
      entries.push({
        assignment,
        check,
        job,
        results: results.get(check.key) ?? [],
      })
      index.set(check.obligation, entries)
    }
  }
  return index
}

function EvidenceRecord({
  data,
  run,
  test,
  matcher,
}: {
  data: Evidence
  run?: Run
  test?: TestCase
  matcher?: Matcher
}) {
  const { navigate } = useWorkspace()
  const { assignment, check, job, results } = data
  const step = test?.steps.find((item) => item.key === check.step)
  const [limit, setLimit] = useState(10)
  const [logs, setLogs] = useState<string | null>(null)
  const trialNumbers = new Map(job?.trials.map((trial) => [trial.id, trial.ordinal]))
  return (
    <div className="matrix-record">
      <div className="inventory-line">
        <button
          className="inventory-link"
          onClick={() => navigate('cases', assignment.case, run && caseLink(run, assignment))}
        >
          {test?.name || assignment.case}
        </button>
        {job && <Status status={job.status} />}
        {job && run && (
          <Button small onClick={() => navigate('runs', run.id, job.id)}>
            Open job
          </Button>
        )}
      </div>
      <div className="muted small-text">
        Step <code>{check.step}</code> ·{' '}
        {job?.host || assignment.hosts.join(', ') || 'No host assigned'} ·{' '}
        {count(assignment.trials, 'trial')}
      </div>
      {step && <CommandBinding step={step} config={assignment.config} />}
      {(job?.reason || assignment.blocked) && (
        <div>{displayOutput(job?.reason || displayReason(assignment.blocked))}</div>
      )}
      {results.slice(0, limit).map((result, i) => (
        <div className="matrix-comparison" key={result.key + result.trial_id + i}>
          <div className="toolbar">
            <Status status={result.verdict} />
            {result.trial_id && (
              <span>Trial {trialNumbers.get(result.trial_id) ?? shortId(result.trial_id)}</span>
            )}
            {result.provisional && <span className="muted">Provisional</span>}
            {job && run && result.attempt_id && (
              <Button
                small
                icon={ScrollText}
                aria-expanded={logs === result.attempt_id}
                onClick={() => setLogs(logs === result.attempt_id ? null : result.attempt_id)}
              >
                {logs === result.attempt_id ? 'Hide step logs' : 'Step logs'}
              </Button>
            )}
          </div>
          {result.reason && <p>{displayOutput(displayReason(result.reason))}</p>}
          <dl className="inventory-facts">
            <dt>Expected</dt>
            <dd>
              <code>{displayOutput(result.expected) || '—'}</code>
            </dd>
            <dt>Observed</dt>
            <dd>
              <code>{displayOutput(observedValue(result, matcher))}</code>
            </dd>
          </dl>
          {job && run && logs && logs === result.attempt_id && (
            <RunLogs run={run} job={job} attemptId={logs} step={result.step} compact />
          )}
        </div>
      ))}
      {results.length > limit && (
        <Button small onClick={() => setLimit(limit + 10)}>
          Show more trials
        </Button>
      )}
    </div>
  )
}

type Detail = {
  config: Labels
  behavior: string
  fact?: Fact
  intent?: CellIntent
}

// Several matrices may request the same behavior under the same conditions.
// An unticked cell stays unticked even when another matrix produced evidence.
function inspectColumn(
  matrix: SpecMatrix,
  selection: Selection,
  action: string,
  rules: ReadonlyMap<string, Behavior>,
  facts: Fact[],
  limit: number,
) {
  const explicit = selection.behavior && matrix.columns.includes('behavior:' + selection.behavior)
  const column = explicit ? 'behavior:' + selection.behavior : 'action:' + action
  const rows: Detail[] = []
  const planned: Fact[] = []
  if (!matrix.columns.includes(column)) return { rows, planned }

  const identity = (config: Labels) => rowKey(matrix.dimensions, config)
  const exact = selection.configuration && identity(selection.configuration)
  const byRow = new Map<string, Fact[]>()
  for (const fact of facts) {
    const key = identity(fact.config)
    if (key === undefined) continue
    const records = byRow.get(key) ?? []
    records.push(fact)
    byRow.set(key, records)
  }
  const candidates = [...rules.values()].filter((rule) =>
    selection.behavior ? rule.key === selection.behavior : rule.action === action,
  )
  for (const [i, { config, cells }] of matrix.variants.entries()) {
    const key = identity(config)
    if (key === undefined || (selection.configuration && exact !== key)) continue
    const intent = cells[column]
    const includes = (behavior: string) =>
      explicit || actionIncludes(matrix, i, column, behavior, rules)
    const records =
      intent === 'required' ? byRow.get(key)?.filter((fact) => includes(fact.behavior)) : undefined
    if (records?.length) {
      for (const fact of records) {
        planned.push(fact)
        if (rows.length <= limit) rows.push({ config, behavior: fact.behavior, fact, intent })
      }
    } else if (rows.length <= limit) {
      // Render authored rules directly. These entries are never counted as
      // obligations and cannot acquire a verdict or a job.
      const before = rows.length
      for (const rule of candidates) {
        if (!includes(rule.key)) continue
        rows.push({ config, behavior: rule.key, intent })
        if (rows.length > limit) break
      }
      if (rows.length === before && !selection.behavior) rows.push({ config, behavior: '', intent })
    }
  }
  return { rows, planned }
}

function intentLabel(intent?: CellIntent) {
  switch (intent) {
    case 'off':
      return 'Unticked'
    case 'required':
      return 'Required · Outside this plan'
    case 'not_applicable':
      return 'Not applicable'
    default:
      return 'Undecided'
  }
}

function RuleFacts({ rule }: { rule: Behavior }) {
  return (
    <dl className="inventory-facts">
      <dt>Expectation</dt>
      <dd>
        {humanize(rule.expectation)}
        {rule.critical && ' · Critical'}
      </dd>
      {requiresCheck(rule) && (
        <>
          <dt>Assertion</dt>
          <dd>{expected(rule)}</dd>
        </>
      )}
      {rule.check.field === 'grade' && (
        <>
          <dt>Rubric</dt>
          <dd>{rule.check.rubric}</dd>
        </>
      )}
      <dt>Origin</dt>
      <dd>
        {humanize(rule.origin)}
        {rule.source && ' · ' + rule.source}
      </dd>
    </dl>
  )
}

export function Inspector({
  selection,
  matrix: draft,
  page,
  plan,
  run,
  facts,
  close,
  edit,
  readOnly,
  decision,
}: {
  selection: Selection | null
  matrix?: SpecMatrix
  page?: SpecMatrix
  plan: Inspectable
  run?: Run
  facts: Fact[]
  close: () => void
  edit: (request: RuleEdit) => void
  readOnly?: boolean
  decision?: ReactNode
}) {
  const { navigate, canWrite, ask, target, revision: workingRevision } = useWorkspace()
  const chat = useChatDock()
  const [limit, setLimit] = useState(15)
  const { definition } = plan
  const selected = selection ? matchingFacts(facts, selection) : []
  const index = useMemo(() => checkIndex(plan, run), [plan, run])
  const links = useMemo(() => casesByBehavior(definition.cases), [definition.cases])
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  const cases = new Map(definition.cases.map((item) => [item.key, item]))
  const behavior = selection?.behavior ? behaviors.get(selection.behavior) : undefined
  const action = definition.actions.find(
    (item) => item.key === (selection?.action ?? behavior?.action),
  )
  const unsaved = !run && draft && draft.key === selection?.matrix
  const saved = page ?? definition.matrices?.find((item) => item.key === selection?.matrix)
  const matrix = unsaved ? draft : saved
  const { rows, planned } = !selection?.matrix
    ? {
        rows: selected.slice(0, limit + 1).map((fact): Detail => ({
          config: fact.config,
          behavior: fact.behavior,
          fact,
        })),
        planned: selected,
      }
    : matrix && action && (!selection.behavior || behavior?.action === action.key)
      ? inspectColumn(matrix, selection, action.key, behaviors, selected, limit)
      : { rows: [], planned: [] }
  const disabled = useMemo(
    () => disabledCaseLookup(definition, plan.scope?.host),
    [definition, plan.scope?.host],
  )
  const summary = summarize(
    planned.filter((item) => !disabled(item)),
    !!run,
  )
  const inactive = planned.filter(disabled).length
  const context = selection?.configuration
    ? configLabel(selection.configuration)
    : page?.product
      ? 'Configurations on this page'
      : 'All configurations'
  const revision = run ? 'Frozen run ' + shortId(run.id) : 'Working revision ' + plan.revision
  const source = matrix ? (matrix.name || matrix.key) + ' · ' + revision : revision
  function askAboutSelection() {
    const cell = saved && selection && resolveCell(definition, saved, selection)
    if (saved && cell) {
      chat.pick(
        matrixSelection(
          {
            target_id: target.id,
            revision: workingRevision,
            run_id: run?.id,
            dirty: !!unsaved,
          },
          saved,
          cell.index,
          cell.column,
        ),
      )
    } else {
      ask(
        `${matrix ? 'Spec Matrix ' + matrix.key : 'Matrix selection'} · ${run ? 'Run ' + run.id : revision} · Operation ${action?.key ?? 'unknown'} · Expected behavior ${behavior?.key ?? 'all'} · ${context}`,
      )
    }
    close()
  }
  const editable = !run && canWrite && !readOnly
  const single = !!(matrix && selection?.configuration && rows.length === 1)
  const focusEvidence = single && run && rows[0].fact?.disposition === 'selected'
  const actionInfo = action && (
    <div>
      <div className="inventory-line">
        <h3>{action.name}</h3>
        {editable && (
          <Button small icon={Pencil} onClick={() => edit({ section: 'actions', value: action })}>
            Edit operation
          </Button>
        )}
      </div>
      {action.description && <p>{action.description}</p>}
      {action.precondition && <p className="muted">Requires {action.precondition}</p>}
    </div>
  )
  return (
    <Drawer
      title={behavior?.name || action?.name || 'Matrix selection'}
      onClose={close}
      description={source + ' · ' + context}
      footer={
        <>
          <Button onClick={askAboutSelection} icon={MessageSquare}>
            Ask in chat
          </Button>
          {run && <Button onClick={() => navigate('runs', run.id)}>Open run</Button>}
          <Button onClick={close}>Done</Button>
        </>
      }
    >
      <div className="stack inventory-detail">
        {!rows.length ? (
          <Empty
            title="No matching obligations"
            description="This selection has no planning records in this revision."
          />
        ) : (
          <>
            {decision}
            {unsaved && (
              <Notice>Unsaved matrix edits. Assertions reflect the saved revision.</Notice>
            )}
            {planned.length > 0 && (!single || (summary.active && summary.state === 'fail')) && (
              <div className="toolbar">
                {inactive !== planned.length && <Light state={summary.state} />}
                {summary.active && summary.state === 'fail' && <Light state="running" />}
                <span className="muted">{summary.breakdown}</span>
                {inactive > 0 && <span className="muted">{inactive} with disabled cases</span>}
              </div>
            )}
            {!plan.assignments && (
              <Notice>Showing saved requirements. Planning data is unavailable.</Notice>
            )}
            {plan.truncated && (
              <Notice tone="warning">Only part of this matrix was planned.</Notice>
            )}
            {!focusEvidence && actionInfo}
            {rows.slice(0, limit).map(({ fact, config, behavior, intent }) => {
              const rule = behaviors.get(behavior)
              const state = fact && stateOf(fact, !!run)
              const records = fact ? (index.get(fact.key) ?? []) : []
              const reason =
                (fact?.disposition === 'selected' && fact.result?.reason) || fact?.reason
              const applicable =
                rule &&
                requiresCheck(rule) &&
                matchesFilters(rule.when, config) &&
                intent !== 'not_applicable'
              return (
                <section
                  className={focusEvidence ? 'matrix-evidence' : undefined}
                  key={fact?.key ?? JSON.stringify([config, behavior])}
                >
                  <div className="inventory-line">
                    <h3>
                      {single && selection?.behavior && rule
                        ? 'Expected behavior'
                        : rule?.name || behavior || 'No expected behavior declared'}
                    </h3>
                    {fact && disabled(fact) ? (
                      <Status status="disabled" label="Case disabled" />
                    ) : state ? (
                      <Light
                        state={state}
                        label={
                          state === 'pass' && rule?.expectation === 'refuse'
                            ? 'Pass · Verified refusal'
                            : undefined
                        }
                      />
                    ) : (
                      <span className="muted">{intentLabel(intent)}</span>
                    )}
                  </div>
                  {!(matrix && selection?.configuration) && (
                    <code className="muted">{configLabel(config)}</code>
                  )}
                  {rule && (
                    <>
                      {rule.description && <p>{rule.description}</p>}
                      {!focusEvidence && <RuleFacts rule={rule} />}
                    </>
                  )}
                  {reason && <p>{displayOutput(displayReason(reason))}</p>}
                  {records.map((data) => (
                    <EvidenceRecord
                      key={data.check.key}
                      data={data}
                      run={run}
                      matcher={rule?.check}
                      test={cases.get(data.assignment.case)}
                    />
                  ))}
                  {rule && applicable && (
                    <CaseReferences
                      run={run}
                      config={config}
                      behavior={rule.key}
                      cases={(links.get(rule.key) ?? []).filter(
                        (test) => (!fact || test.disabled) && matchesCase(test, config),
                      )}
                    />
                  )}
                  {focusEvidence && (
                    <details className="matrix-rule">
                      <summary>Operation and rule details</summary>
                      {actionInfo}
                      {rule && <RuleFacts rule={rule} />}
                    </details>
                  )}
                  {editable && action && !rule && (!fact || fact.disposition === 'unspecified') && (
                    <Button
                      small
                      icon={Plus}
                      onClick={() => {
                        const value = newBehavior(action.key)
                        value.when = Object.fromEntries(
                          Object.entries(config).map(([key, val]) => [key, [val]]),
                        )
                        edit({ section: 'behaviors', value, creating: true })
                      }}
                    >
                      Add expected behavior for this configuration
                    </Button>
                  )}
                  {editable && rule && (
                    <div className="toolbar">
                      <Button
                        small
                        icon={Pencil}
                        onClick={() => edit({ section: 'behaviors', value: rule })}
                      >
                        {matrix?.product
                          ? 'Edit shared expected behavior'
                          : 'Edit expected behavior'}
                      </Button>
                      {applicable && (
                        <Button
                          small
                          icon={Plus}
                          onClick={() =>
                            navigate(
                              'cases',
                              '~new',
                              JSON.stringify({ behavior: rule.key, configuration: config }),
                            )
                          }
                        >
                          Add test case
                        </Button>
                      )}
                    </div>
                  )}
                </section>
              )
            })}
            {rows.length > limit && (
              <Button onClick={() => setLimit(limit + 15)}>
                {matrix ? 'Show more details' : 'Show more obligations'}
              </Button>
            )}
          </>
        )}
      </div>
    </Drawer>
  )
}
