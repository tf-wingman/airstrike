// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { JobDetail } from './job'
import { sample, workspace } from './tests/sample'

afterEach(cleanup)

it('keeps the assessed attempt distinct from a later sample and switches archived logs', async () => {
  const run = sample()
  const selected = run.jobs[0].trials[0]
  selected.attempts.push({
    ...selected.attempts[0],
    id: 'extra',
    ordinal: 2,
    observations: [{ ...selected.attempts[0].observations[0], stdout: 'ok' }],
  })
  const context = workspace(run)
  render(
    <WorkspaceContext.Provider value={context}>
      <JobDetail run={run} job={run.jobs[0]} stale={false} onUpdate={vi.fn()} />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText(/assessment uses attempt/)).toBeTruthy()
  expect(screen.queryByText('Expectation contradicted')).toBeNull()
  fireEvent.change(screen.getByLabelText('Trial and attempt'), { target: { value: 'attempt' } })
  expect(screen.getByText('Expectation contradicted')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Logs' }))
  await screen.findByText('No log entries recorded yet.')
  expect(context.api.logs).toHaveBeenCalledWith(
    run.id,
    expect.objectContaining({ attempt_id: 'attempt' }),
    expect.any(AbortSignal),
  )
})

it('shows build and fixture phases before the case and leaves unobserved work unresolved', () => {
  const run = sample()
  const test = run.plan.definition.cases[0]
  test.build = 'compile'
  test.fixture = 'prepare'
  run.jobs[0].status = 'running'
  const attempt = run.jobs[0].trials[0].attempts[0]
  attempt.status = 'running'
  attempt.observations = []
  run.assessment.checks = []
  render(
    <WorkspaceContext.Provider value={workspace(run)}>
      <JobDetail run={run} job={run.jobs[0]} stale={false} onUpdate={vi.fn()} />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByRole('heading', { level: 2, name: 'Execution timeline' })).toBeTruthy()
  expect(
    screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent),
  ).toEqual(['Build', 'Prepare fixture', 'Send'])
  expect(screen.getByText('In progress')).toBeTruthy()
  expect(screen.getAllByText('No observation')).toHaveLength(2)
})

it('opens the exact configuration when a frozen case contributed more than one job', () => {
  const run = sample()
  run.plan.assignments.unshift({
    ...run.plan.assignments[0],
    key: 'other',
    config: { os: 'other' },
  })
  render(
    <WorkspaceContext.Provider value={workspace(run)}>
      <JobDetail run={run} job={run.jobs[0]} stale={false} onUpdate={vi.fn()} />
    </WorkspaceContext.Provider>,
  )
  const href = screen.getByRole('link', { name: 'Frozen revision 1' }).getAttribute('href')!
  expect(decodeURIComponent(href)).toBe(
    '#/targets/project/cases/request/{"run":"first-run","assignment":"assignment"}',
  )
})
