import type {
  Assignment,
  Behavior,
  CheckResult,
  Job,
  PlannedCheck,
  Run,
  TestCase,
} from '../../generated'
import { attachResults, configLabel, stateOf, type Fact } from '../matrix/projection'
import { activeSteps } from './steps'

export interface Contribution {
  assignment: Assignment
  check: PlannedCheck
  job?: Job
  test?: TestCase
  results: CheckResult[]
}

export interface Result {
  key: string
  label: string
  config: string
  fact: Fact
  behavior?: Behavior
  contributions: Contribution[]
  provisional: boolean
  state: ReturnType<typeof stateOf>
}

export const changes = {
  added: 'Added',
  removed: 'Removed',
  scope: 'Scope changed',
  inputs: 'Inputs changed',
  decision: 'Verdict changed',
  grade: 'Provisional status changed',
  same: 'Unchanged',
}

export interface ResultRow {
  key: string
  current?: Result
  prior?: Result
  change?: keyof typeof changes
  differences: string[]
}

function records(run: Run) {
  const { definition, assignments, obligations } = run.plan
  const actions = new Map(definition.actions.map((item) => [item.key, item]))
  const behaviors = new Map(definition.behaviors.map((item) => [item.key, item]))
  const cases = new Map(definition.cases.map((item) => [item.key, item]))
  const jobs = new Map(run.jobs.map((job) => [job.assignment_key, job]))
  const results = new Map<string, CheckResult[]>()
  for (const check of run.assessment.checks) {
    const list = results.get(check.key) ?? []
    list.push(check)
    results.set(check.key, list)
  }
  const links = new Map<string, Contribution[]>()
  for (const assignment of assignments) {
    const test = cases.get(assignment.case)
    const job = jobs.get(assignment.key)
    for (const check of assignment.checks) {
      const list = links.get(check.obligation) ?? []
      list.push({ assignment, check, test, job, results: results.get(check.key) ?? [] })
      links.set(check.obligation, list)
    }
  }
  const records = new Map<string, Result>()
  for (const fact of attachResults(obligations, run.assessment.cells)) {
    const behavior = behaviors.get(fact.behavior)
    const contributions = links.get(fact.key) ?? []
    records.set(fact.key, {
      key: fact.key,
      fact,
      behavior,
      label: behavior?.name || fact.behavior || actions.get(fact.action)?.name || fact.action,
      config: configLabel(fact.config),
      contributions,
      provisional: contributions.some((item) => item.results.some((result) => result.provisional)),
      state: stateOf(fact, true),
    })
  }
  return records
}

// The planner keys each obligation by action, behavior and configuration.
// Its digest separately identifies the exact promise in that revision.
function changedKeys<T extends { key: string }>(current: T[], prior: T[]) {
  const previous = new Map(prior.map((item) => [item.key, item]))
  const changed = new Set<string>()
  for (const item of current) {
    if (JSON.stringify(item) !== JSON.stringify(previous.get(item.key))) changed.add(item.key)
    previous.delete(item.key)
  }
  for (const key of previous.keys()) changed.add(key)
  return changed
}

function compareInputs(run: Run, baseline: Run) {
  const now = run.plan
  const then = baseline.plan
  const cases = changedKeys(now.definition.cases, then.definition.cases)
  const agents = changedKeys(now.definition.agents, then.definition.agents)
  const hosts = changedKeys(now.definition.hosts, then.definition.hosts)
  const programs = changedKeys(now.definition.programs, then.definition.programs)
  const policy = (plan: Run['plan']) =>
    plan.scope.policy ??
    plan.definition.campaigns.find((item) => item.key === plan.scope.campaign)?.policy
  const policyChanged = policy(now) !== policy(then)
  const sliceChanged =
    now.scope.slice?.number !== then.scope.slice?.number ||
    now.scope.slice?.rows !== then.scope.slice?.rows

  return (current: Result, prior: Result) => {
    const changed = new Set<string>()
    if (current.fact.digest !== prior.fact.digest) changed.add('Expectation')
    if (now.source !== then.source || now.source_revision !== then.source_revision)
      changed.add('Source revision')
    if (now.compiler !== then.compiler) changed.add('Compiler')
    if (run.assessment.evaluator !== baseline.assessment.evaluator) changed.add('Evaluator')
    if (now.scope.seed !== then.scope.seed || policyChanged || sliceChanged) changed.add('Sampling')
    if (current.behavior && agents.has(current.behavior.check.judge)) changed.add('Judge')
    const before = new Map(prior.contributions.map((link) => [link.check.key, link]))
    for (const { assignment, check, test, job } of current.contributions) {
      const old = before.get(check.key)
      before.delete(check.key)
      if (!old) {
        changed.add('Assertion set')
        continue
      }
      if (assignment.case !== old.assignment.case || cases.has(assignment.case)) changed.add('Case')
      if (test?.fixture !== old.test?.fixture) changed.add('Fixture')
      if (test?.build !== old.test?.build) changed.add('Build')
      if (test && (agents.size || programs.size)) {
        const active = activeSteps(test, assignment)
        if (active.some((step) => step.task.kind === 'agent' && agents.has(step.task.agent)))
          changed.add('Driver')
        if (active.some((step) => programs.has(step.parser))) changed.add('Parser')
      }
      if (
        assignment.trials !== old.assignment.trials ||
        assignment.min_pass !== old.assignment.min_pass
      )
        changed.add('Sampling')
      if (
        job?.host !== old.job?.host ||
        job?.build_host !== old.job?.build_host ||
        (job && (hosts.has(job.host) || hosts.has(job.build_host)))
      )
        changed.add('Host')
      if (check.digest !== old.check.digest) changed.add('Assertion')
    }
    if (before.size) changed.add('Assertion set')
    return [...changed]
  }
}

const priority: Result['state'][] = [
  'fail',
  'error',
  'blocked',
  'inconclusive',
  'unavailable',
  'missing',
  'unspecified',
  'running',
  'not_run',
  'pass',
]

export function compareRuns(run: Run, baseline?: Run) {
  if (baseline && baseline.target_id !== run.target_id)
    throw new Error('Choose a run in this Target.')
  const current = records(run)
  const prior = baseline ? records(baseline) : undefined
  const differences = baseline && compareInputs(run, baseline)
  const rows: ResultRow[] = []
  for (const [key, result] of current) {
    const previous = prior?.get(key)
    const row: ResultRow = { key, current: result, prior: previous, differences: [] }
    if (prior && differences) {
      prior.delete(key)
      if (!previous) row.change = 'added'
      else if (previous.fact.disposition !== result.fact.disposition) row.change = 'scope'
      else {
        row.differences = differences(result, previous)
        if (row.differences.some((input) => input !== 'Source revision')) row.change = 'inputs'
        else if (previous.state !== result.state) row.change = 'decision'
        else if (previous.provisional !== result.provisional) row.change = 'grade'
        else row.change = 'same'
      }
    }
    rows.push(row)
  }
  prior?.forEach((result, key) =>
    rows.push({ key, prior: result, differences: [], change: 'removed' }),
  )
  function rank(row: ResultRow) {
    const index = priority.indexOf((row.current ?? row.prior)!.state)
    return (index < 0 ? priority.length : index) + (row.change === 'same' ? priority.length + 1 : 0)
  }
  return rows.sort((a, b) => rank(a) - rank(b))
}
