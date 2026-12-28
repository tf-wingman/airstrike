// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { Plan } from '../../generated'
import { WorkspaceContext, type Selection } from '../../workspace'
import { sample, workspace } from '../execution/tests/sample'
import { LaunchDialog } from './index'

function mount(plan: Plan, selection: Selection = {}) {
  const run = sample()
  const state = workspace(run)
  state.snapshot.definition.campaigns.push({
    key: 'smoke',
    name: 'Smoke',
    retired: false,
    cases: [],
    behaviors: [],
    policy: 'risk',
    description: '',
    when: {},
  })
  state.snapshot.definition.hosts.push({
    key: 'lab',
    name: 'Test lab',
    test: true,
    build: false,
    disabled: false,
    binding: '',
    transport: 'local',
    platform: '',
    architecture: '',
    notes: '',
    labels: {},
    capacity: {},
    parallelism: 1,
  })
  state.api.preview = vi.fn().mockImplementation(async (scope) => ({ ...plan, scope }))
  state.api.start = vi.fn().mockResolvedValue(run)
  render(
    <WorkspaceContext.Provider value={state}>
      <LaunchDialog selection={selection} onClose={vi.fn()} />
    </WorkspaceContext.Provider>,
  )
  return state
}

afterEach(cleanup)

it('refuses a preview that silently drops a pinned Host or selected case', async () => {
  const plan = sample().plan
  const state = mount(plan, { campaign_id: 'smoke', host_id: 'lab', case_id: 'request' })
  vi.mocked(state.api.preview).mockResolvedValue(plan)
  await screen.findByText(/preview changed the requested scope/)
  expect((screen.getByRole('button', { name: 'Start run' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  expect(state.api.start).not.toHaveBeenCalled()
})

it('previews a Host and Campaign intersection, then starts only the reviewed plan digest', async () => {
  const user = userEvent.setup()
  const plan = sample().plan
  const state = mount(plan, { campaign_id: 'smoke', host_id: 'lab', case_id: 'request' })
  const button = screen.getByRole('button', { name: 'Start run' }) as HTMLButtonElement
  expect(button.disabled).toBe(true)
  await screen.findByText('Plan preview')
  const scope = { ...plan.scope, host: 'lab', cases: ['request'] }
  expect(state.api.preview).toHaveBeenCalledWith(scope, expect.any(AbortSignal))
  expect(state.api.start).not.toHaveBeenCalled()
  await user.click(button)
  expect(state.api.start).toHaveBeenCalledWith({ scope, digest: plan.digest })
  expect(state.navigate).toHaveBeenCalledWith('runs', 'first-run')
})

it('invalidates a preview as soon as any selector changes', async () => {
  const user = userEvent.setup()
  const state = mount(sample().plan)
  await screen.findByText('Plan preview')
  await user.selectOptions(screen.getByRole('combobox', { name: 'Test Host' }), 'lab')
  expect(screen.queryByText('Plan preview')).toBeNull()
  await waitFor(() => expect(state.api.preview).toHaveBeenCalledTimes(2))
  expect(state.api.start).not.toHaveBeenCalled()
})

it.each(['stale', 'empty', 'truncated'])('prevents launching a %s plan', async (reason) => {
  const plan = sample().plan
  if (reason === 'stale') plan.revision++
  if (reason === 'empty') plan.assignments = []
  if (reason === 'truncated') plan.truncated = true
  const state = mount(plan)
  await screen.findByText(/This Target changed|No jobs match|This plan is incomplete/)
  expect((screen.getByRole('button', { name: 'Start run' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  expect(state.api.start).not.toHaveBeenCalled()
})

it('explains the effective Campaign policy and any one-off override', async () => {
  const user = userEvent.setup()
  mount(sample().plan, { campaign_id: 'smoke' })
  expect(screen.getByText('Select critical behaviors and cases tagged “risk”.')).toBeTruthy()
  await user.selectOptions(screen.getByRole('combobox', { name: 'Coverage' }), 'pairwise')
  expect(
    screen.getByText('Cover feasible pairs of dimension values for each behavior.'),
  ).toBeTruthy()
})
