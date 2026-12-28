import { expect, it } from 'vitest'
import type { Incident, Job, Run, TestCase } from '../../generated'
import { capacity, claiming, onHost, placements } from './activity'
import { newResource } from './records'

function run(...jobs: Partial<Job>[]) {
  const scenario: Partial<TestCase> = { key: 'test', claims: { disk: 4, cores: 2 } }
  return {
    id: 'run',
    jobs: jobs.map((job, i) => ({
      id: 'job-' + i,
      assignment_key: 'a',
      status: 'running',
      host: 'alpha',
      build_host: 'beta',
      trials: [],
      ...job,
    })),
    plan: {
      scope: { host: '' },
      assignments: [{ key: 'a', case: 'test' }],
      definition: {
        cases: [scenario],
        resources: [{ ...newResource(), key: 'disk', hosts: ['alpha', 'beta'] }],
      },
    },
  } as Run
}

it('counts one shared volume pool, host-local cores and distinct builder reservations', () => {
  const entries = placements(run({}, { host: 'beta' }), [])
  expect(capacity(claiming(entries, 'disk'), 12, 'disk')).toMatchObject({ used: 8, free: 4 })
  expect(capacity(claiming(entries, 'cores', 'alpha'), 8, 'cores')).toMatchObject({
    used: 2,
    free: 6,
  })
  expect(capacity(claiming(entries, 'disk', 'alpha'), 8, 'disk').used).toBe(0)
  expect(capacity(onHost(entries, 'beta'), 3)).toMatchObject({ used: 2, free: 1 })
})

it('does not allocate an explicit stop until there is an admitted attempt', () => {
  const frozen = run({ status: 'stopped', held: true })
  expect(capacity(placements(frozen, []), 1).used).toBe(0)
  frozen.jobs[0].trials = [{ attempts: [{ status: 'stopped' }] }] as Job['trials']
  expect(capacity(placements(frozen, []), 1).used).toBe(1)
})

it('shows unassigned pinned jobs on the requested host without consuming any slots', () => {
  const queued = run({ status: 'queued', host: '', build_host: '' })
  queued.plan.scope.host = 'alpha'
  const entries = placements(queued, [])
  expect(onHost(entries, 'alpha')).toHaveLength(1)
  expect(onHost(entries, 'beta')).toHaveLength(0)
  expect(capacity(entries, 1)).toMatchObject({ used: 0, free: 1 })
})

it('shows quarantine until its own incident is resolved, preserving historical state', () => {
  const frozen = run({ status: 'error', quarantined: true })
  const incident = { id: 'ticket', run_id: 'run', job_id: 'job-0', status: 'open' } as Incident
  expect(capacity(placements(frozen, [incident]), 2)).toMatchObject({
    used: 1,
    free: 0,
    quarantined: true,
  })
  expect(placements(frozen, [{ ...incident, status: 'resolved', job_id: 'other' }])).toHaveLength(1)
  expect(placements(frozen, [{ ...incident, status: 'resolved' }])).toHaveLength(0)
  expect(frozen.jobs[0].quarantined).toBe(true)
})
