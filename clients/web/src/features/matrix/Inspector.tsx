import './inspector.css'
import { useMemo, useState } from 'react'
import { MessageSquare, Pencil, Plus, ScrollText } from 'lucide-react'
import type {
  Assignment,
  CheckResult,
  Job,
  Matcher,
  Plan,
  PlannedCheck,
  Run,
  TestCase,
} from '../../generated'
import { Button, Drawer, Empty, Notice, Status, humanize, shortId } from '../../ui'
import { useWorkspace } from '../../workspace'
import { RunLogs } from '../execution/evidence'
import { displayOutput, observedValue } from '../execution/output'
import { count } from '../resources/shared'
import { caseLink, matchesCase, matchesFilters } from './case-link'
import { newBehavior, requiresCheck } from './declarations'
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

function CaseReferences({ cases, run }: { cases: TestCase[]; run?: Run }) {
  const { navigate } = useWorkspace()
  const [limit, setLimit] = useState(5)
  if (!cases.length) return null
  return (
    <div className="matrix-case-references">
      <h4>Linked test cases</h4>
      {cases.slice(0, limit).map((test) => (
        <div className="inventory-line" key={test.key}>
          <button
            type="button"
            className="inventory-link"
            onClick={() => navigate('cases', test.key, run?.id)}
          >
            {test.name || test.key}
          </button>
          {test.disabled ? (
            <Status status="disabled" />
          ) : (
            <span className="muted">Unscheduled</span>
          )}
        </div>
      ))}
      {cases.length > limit && (
        <Button small onClick={() => setLimit(limit + 10)}>
          Show more cases
        </Button>
      )}
      {cases.some((test) => test.disabled) && (
        <p className="small-text muted">Disabled cases supply no checks to this plan.</p>
      )}
    </div>
  )
}

function checkIndex(plan: Plan, run?: Run) {
  const jobs = new Map(run?.jobs.map((job) => [job.assignment_key, job]))
  const results = new Map<string, CheckResult[]>()
  for (const result of run?.assessment.checks ?? []) {
    const id = result.key
    const entries = results.get(id) ?? []
    entries.push(result)
    results.set(id, entries)
  }
  const index = new Map<string, Evidence[]>()
  for (const assignment of plan.assignments) {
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
  caseName,
  matcher,
}: {
  data: Evidence
  run?: Run
  caseName: string
  matcher?: Matcher
}) {
  const { navigate } = useWorkspace()
  const { assignment, check, job, results } = data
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
          {caseName}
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
      {(job?.reason || assignment.blocked) && (
        <div>{displayOutput(job?.reason || assignment.blocked)}</div>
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
          {result.reason && <p>{displayOutput(result.reason)}</p>}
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
            <RunLogs run={run} job={job} attemptId={logs} step={result.step} />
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

export function Inspector({
  selection,
  plan,
  run,
  facts,
  close,
  edit,
}: {
  selection: Selection | null
  plan: Plan
  run?: Run
  facts: Fact[]
  close: () => void
  edit: (request: RuleEdit) => void
}) {
  const { navigate, canWrite, ask } = useWorkspace()
  const [limit, setLimit] = useState(15)
  const { definition } = plan
  const selected = selection ? matchingFacts(facts, selection) : []
  const summary = summarize(selected, !!run)
  const index = useMemo(() => checkIndex(plan, run), [plan, run])
  const links = useMemo(() => casesByBehavior(definition.cases), [definition.cases])
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  const cases = new Map(definition.cases.map((item) => [item.key, item.name]))
  const behavior = selection?.behavior ? behaviors.get(selection.behavior) : undefined
  const action = definition.actions.find(
    (item) => item.key === (selection?.action ?? behavior?.action),
  )
  const context = selection?.configuration
    ? configLabel(selection.configuration)
    : 'All configurations'
  const source = run ? 'Frozen run ' + shortId(run.id) : 'Working revision ' + plan.revision
  const editable = !run && canWrite
  return (
    <Drawer
      title={behavior?.name || action?.name || 'Matrix selection'}
      onClose={close}
      description={source + ' · ' + context}
      footer={
        <>
          <Button
            onClick={() =>
              ask(
                `Matrix selection · ${run ? 'Run ' + run.id : source} · Action ${action?.key ?? 'unknown'} · Behavior ${behavior?.key ?? 'all'} · ${context}`,
              )
            }
            icon={MessageSquare}
          >
            Ask in chat
          </Button>
          {run && <Button onClick={() => navigate('runs', run.id)}>Open run</Button>}
          <Button onClick={close}>Done</Button>
        </>
      }
    >
      <div className="stack inventory-detail">
        {!selected.length ? (
          <Empty
            title="No matching obligations"
            description="This selection has no planning records in this revision."
          />
        ) : (
          <>
            <div className="toolbar">
              <Light state={summary.state} />
              {summary.active && summary.state === 'fail' && <Light state="running" />}
              <span className="muted">{summary.breakdown}</span>
            </div>
            {plan.truncated && (
              <Notice tone="warning">Only part of this matrix was planned.</Notice>
            )}
            {action && (
              <div>
                <div className="inventory-line">
                  <h3>{action.name}</h3>
                  {editable && (
                    <Button
                      small
                      icon={Pencil}
                      onClick={() => edit({ section: 'actions', value: action })}
                    >
                      Edit action
                    </Button>
                  )}
                </div>
                {action.description && <p>{action.description}</p>}
                {action.precondition && <p className="muted">Requires {action.precondition}</p>}
              </div>
            )}
            {selected.slice(0, limit).map((fact) => {
              const rule = behaviors.get(fact.behavior)
              const state = stateOf(fact, !!run)
              const records = index.get(fact.key) ?? []
              const reason = (fact.disposition === 'selected' && fact.result?.reason) || fact.reason
              return (
                <section key={fact.key}>
                  <div className="inventory-line">
                    <h3>{rule?.name || fact.behavior || 'No behavior declared'}</h3>
                    <Light
                      state={state}
                      label={
                        state === 'pass' && rule?.expectation === 'refuse'
                          ? 'Pass · Verified refusal'
                          : undefined
                      }
                    />
                  </div>
                  <code className="muted">{configLabel(fact.config)}</code>
                  {rule && (
                    <>
                      {rule.description && <p>{rule.description}</p>}
                      <dl className="inventory-facts">
                        <dt>Expectation</dt>
                        <dd>
                          {humanize(rule.expectation)}
                          {rule.critical && ' · Critical'}
                        </dd>
                        {requiresCheck(rule) && (
                          <>
                            <dt>Check</dt>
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
                    </>
                  )}
                  {reason && <p>{displayOutput(reason)}</p>}
                  {records.map((data) => (
                    <EvidenceRecord
                      key={data.check.key}
                      data={data}
                      run={run}
                      matcher={rule?.check}
                      caseName={cases.get(data.assignment.case) || data.assignment.case}
                    />
                  ))}
                  {rule && requiresCheck(rule) && matchesFilters(rule.when, fact.config) && (
                    <CaseReferences
                      run={run}
                      cases={(links.get(rule.key) ?? []).filter(
                        (test) => test.disabled && matchesCase(test, fact.config),
                      )}
                    />
                  )}
                  {editable && !rule && fact.disposition === 'unspecified' && (
                    <Button
                      small
                      icon={Plus}
                      onClick={() => {
                        const value = newBehavior(fact.action)
                        value.when = Object.fromEntries(
                          Object.entries(fact.config).map(([key, val]) => [key, [val]]),
                        )
                        edit({ section: 'behaviors', value, creating: true })
                      }}
                    >
                      Add behavior for this configuration
                    </Button>
                  )}
                  {editable && rule && (
                    <div className="toolbar">
                      <Button
                        small
                        icon={Pencil}
                        onClick={() => edit({ section: 'behaviors', value: rule })}
                      >
                        Edit behavior
                      </Button>
                      {requiresCheck(rule) && (
                        <Button
                          small
                          icon={Plus}
                          onClick={() =>
                            navigate(
                              'cases',
                              '~new',
                              JSON.stringify({ behavior: rule.key, configuration: fact.config }),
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
            {selected.length > limit && (
              <Button onClick={() => setLimit(limit + 15)}>Show more obligations</Button>
            )}
          </>
        )}
      </div>
    </Drawer>
  )
}
