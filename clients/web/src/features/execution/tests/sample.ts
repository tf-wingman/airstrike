import { vi } from 'vitest'
import type { Counts, Run, RunSummary, Target } from '../../../generated'
import type { Workspace } from '../../../workspace'

const at = '2026-01-05T09:01:00Z'
const counts: Counts = {
  pass: 0,
  fail: 1,
  error: 0,
  blocked: 0,
  inconclusive: 0,
  running: 0,
  not_run: 0,
}

export function sample(id = 'first-run'): Run {
  return {
    id,
    target_id: 'project',
    revision: 4,
    parent_run_id: null,
    status: 'finished',
    actor: 'operator',
    created_at: at,
    started_at: at,
    finished_at: at,
    plan: {
      target_id: 'project',
      revision: 1,
      source: 'fixture',
      source_revision: 'src-101',
      compiler: 'planner',
      digest: 'plan-digest',
      warnings: [],
      truncated: false,
      scope: {
        campaign: 'smoke',
        host: '',
        cases: [],
        behaviors: [],
        when: {},
        policy: null,
        seed: 0,
      },
      definition: {
        hosts: [],
        resources: [],
        dimensions: [],
        exclusions: [],
        campaigns: [],
        agents: [],
        programs: [],
        actions: [
          {
            key: 'send',
            name: 'Send request',
            description: '',
            precondition: '',
            origin: 'manual',
            source: '',
          },
        ],
        behaviors: [
          {
            key: 'ack',
            action: 'send',
            name: 'Acknowledge request',
            description: '',
            when: {},
            expectation: 'allow',
            check: {
              field: 'stdout',
              comparison: 'equals',
              value: 'ok',
              pointer: '',
              judge: '',
              rubric: '',
            },
            origin: 'inferred',
            source: '',
            critical: true,
          },
        ],
        cases: [
          {
            key: 'request',
            name: 'Request cycle',
            description: '',
            when: {},
            labels: {},
            claims: {},
            tags: [],
            hosts: [],
            requires: [],
            build: '',
            fixture: '',
            trials: 1,
            min_pass: 1,
            exclusive: false,
            disabled: false,
            origin: 'manual',
            source: '',
            steps: [
              {
                key: 'invoke',
                name: 'Send',
                action: 'send',
                behaviors: ['ack'],
                requires: [],
                timeout_ms: 5000,
                task: { kind: 'echo', text: 'oops', delay_ms: 0 },
                parser: '',
              },
            ],
          },
        ],
      },
      assignments: [
        {
          key: 'assignment',
          case: 'request',
          config: { os: 'test' },
          hosts: ['lab'],
          build_hosts: [],
          requires: [],
          trials: 1,
          min_pass: 1,
          blocked: '',
          reasons: [],
          checks: [
            {
              key: 'check',
              step: 'invoke',
              behavior: 'ack',
              obligation: 'obligation',
              digest: 'check-digest',
            },
          ],
        },
      ],
      obligations: [
        {
          key: 'obligation',
          action: 'send',
          behavior: 'ack',
          config: { os: 'test' },
          disposition: 'selected',
          reason: '',
          checks: ['check'],
          digest: 'contract',
        },
      ],
    },
    jobs: [
      {
        id: 'job',
        assignment_key: 'assignment',
        host: 'lab',
        build_host: '',
        status: 'finished',
        reason: '',
        held: false,
        quarantined: false,
        started_at: at,
        finished_at: at,
        trials: [
          {
            id: 'trial',
            ordinal: 1,
            attempts: [
              {
                id: 'attempt',
                ordinal: 1,
                status: 'finished',
                reason: '',
                started_at: at,
                finished_at: at,
                observations: [
                  {
                    step: 'invoke',
                    state: 'completed',
                    exit_code: 0,
                    stdout: 'oops',
                    stderr: '',
                    http_status: null,
                    data: { raw: true },
                    message: '',
                    duration_ms: 35,
                    observed_at: at,
                    grades: [],
                    files: [],
                  },
                ],
              },
            ],
          },
        ],
      },
    ],
    assessment: {
      evaluator: 'grader',
      digest: 'assessment-digest',
      verdict: 'fail',
      counts: { ...counts },
      coverage: {
        selected: 1,
        applicable: 1,
        evaluated: 1,
        gaps: 0,
        excluded: 0,
        unselected: 0,
        not_applicable: 0,
        invalid: 0,
        missing: 0,
        truncated: false,
      },
      cells: [
        {
          obligation: 'obligation',
          verdict: 'fail',
          reason: 'Mismatch',
          counts: { ...counts },
          active: false,
        },
      ],
      checks: [
        {
          key: 'check',
          assignment_key: 'assignment',
          behavior: 'ack',
          step: 'invoke',
          trial_id: 'trial',
          attempt_id: 'attempt',
          verdict: 'fail',
          expected: 'stdout equals ok',
          actual: 'oops',
          reason: 'Expectation contradicted',
          provisional: true,
        },
      ],
    },
  }
}

export function summary(run: Run): RunSummary {
  const { plan, jobs, assessment, ...rest } = run
  return {
    ...rest,
    digest: plan.digest,
    source_revision: plan.source_revision,
    scope: plan.scope,
    cases: plan.assignments.map((item) => item.case),
    hosts: jobs.map((item) => item.host),
    job_count: jobs.length,
    finished_jobs: jobs.length,
    counts: assessment.counts,
  }
}

export function workspace(run: Run, overrides: Partial<Workspace> = {}): Workspace {
  const target: Target = {
    id: run.target_id,
    name: 'Fixture',
    source: run.plan.source,
    source_revision: run.plan.source_revision,
    description: '',
    revision: run.plan.revision,
    access: 'operator',
    archived: false,
    created_at: at,
    updated_at: at,
  }
  return {
    target,
    runs: [summary(run)],
    latestRun: run,
    snapshot: { target, definition: run.plan.definition },
    route: { targetId: target.id, page: 'runs', id: run.id },
    canWrite: true,
    stale: false,
    api: { logs: vi.fn().mockResolvedValue({ entries: [], next: 0, more: false }) },
    launch: vi.fn(),
    ask: vi.fn(),
    navigate: vi.fn(),
    notice: vi.fn(),
    refresh: vi.fn(),
    ...overrides,
  } as unknown as Workspace
}
