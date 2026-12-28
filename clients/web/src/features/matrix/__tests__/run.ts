import type { Behavior, Run } from '../../../generated'
import { blankEntries, newBehavior, newCase } from '../declarations'

export function preparedRun(): Run {
  const read = { ...blankEntries.actions, key: 'read', name: 'Read' }
  const denied: Behavior = {
    ...newBehavior('read'),
    key: 'denied',
    name: 'Denies access',
    expectation: 'refuse',
  }
  denied.check.value = '1'
  const test = { ...newCase(denied), key: 'private', name: 'Private resource' }
  const counts = { pass: 1, fail: 0, error: 0, blocked: 0, inconclusive: 0, not_run: 0, running: 0 }
  const date = '2026-01-01T12:00:00Z'
  return {
    id: 'record',
    target_id: 'target',
    parent_run_id: null,
    revision: 3,
    actor: 'owner',
    status: 'finished',
    created_at: date,
    started_at: date,
    finished_at: date,
    plan: {
      target_id: 'target',
      revision: 1,
      source: 'source',
      source_revision: 'v1',
      digest: 'accepted',
      compiler: '1',
      scope: { campaign: '', host: '', cases: [], behaviors: [], when: {}, policy: null, seed: 0 },
      warnings: [],
      truncated: false,
      definition: {
        actions: [read],
        behaviors: [denied],
        cases: [test],
        agents: [],
        programs: [],
        hosts: [],
        resources: [],
        campaigns: [],
        dimensions: [{ key: 'mode', name: 'Mode', values: ['safe'] }],
        exclusions: [],
      },
      assignments: [
        {
          key: 'assignment',
          case: 'private',
          config: { mode: 'safe' },
          hosts: ['runner'],
          build_hosts: [],
          requires: [],
          checks: [
            {
              key: 'check',
              step: 'step-1',
              behavior: 'denied',
              obligation: 'must-refuse',
              digest: 'match',
            },
          ],
          trials: 1,
          min_pass: 1,
          blocked: '',
          reasons: [],
        },
      ],
      obligations: [
        {
          key: 'must-refuse',
          action: 'read',
          behavior: 'denied',
          config: { mode: 'safe' },
          disposition: 'selected',
          reason: '',
          checks: ['check'],
          digest: 'rule',
        },
      ],
    },
    jobs: [
      {
        id: 'job',
        assignment_key: 'assignment',
        host: 'runner',
        build_host: '',
        status: 'finished',
        reason: '',
        held: false,
        quarantined: false,
        started_at: date,
        finished_at: date,
        trials: [{ id: 'trial', ordinal: 1, attempts: [] }],
      },
    ],
    assessment: {
      evaluator: '1',
      digest: 'received',
      cells: [{ obligation: 'must-refuse', verdict: 'pass', reason: '', counts, active: false }],
      checks: [
        {
          key: 'check',
          assignment_key: 'assignment',
          step: 'step-1',
          behavior: 'denied',
          trial_id: 'trial',
          attempt_id: null,
          verdict: 'pass',
          expected: 'exit_code equals 1',
          actual: '1',
          reason: 'Verified refusal',
          provisional: false,
        },
      ],
      counts,
      verdict: 'pass',
      coverage: {
        applicable: 1,
        selected: 1,
        evaluated: 1,
        gaps: 0,
        excluded: 0,
        unselected: 0,
        not_applicable: 0,
        invalid: 0,
        missing: 0,
        truncated: false,
      },
    },
  }
}
