// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { LaunchScope, Plan } from '../../generated'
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

function preview(scope: LaunchScope): Plan {
  const plan = sample().plan
  if (!scope.slice) return { ...plan, scope }
  const { rows, number } = scope.slice
  const total = 130
  const configuration_range = {
    first: (number - 1) * rows + 1,
    last: Math.min(total, number * rows),
    total,
    slices: Math.ceil(total / rows),
  }
  return { ...plan, scope, digest: 'slice-' + number, configuration_range }
}

it('opens the filters from a truncated preview, keeps all pins and starts only the selected slice', async () => {
  const user = userEvent.setup()
  const plan = sample().plan
  const state = mount(plan, { campaign_id: 'smoke', host_id: 'lab', case_id: 'request' })
  vi.mocked(state.api.preview).mockImplementation(async (scope) =>
    scope.slice ? preview(scope) : { ...plan, scope, truncated: true, assignments: [] },
  )
  await user.click(await screen.findByRole('button', { name: 'Preview slice 1 with 64 rows' }))
  const number = screen.getByLabelText('Slice number')
  expect(document.activeElement).toBe(number)
  expect(number.closest('details')?.open).toBe(true)
  await screen.findByText(/Slice 1 of 3 · Configuration rows 1–64 of 130/)
  await user.clear(number)
  expect(screen.getByRole('alert').textContent).toContain('slice number')
  expect(screen.queryByText('Plan preview')).toBeNull()
  expect((screen.getByRole('button', { name: 'Start slice' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  await user.type(number, '3')
  await screen.findByText(/Slice 3 of 3 · Configuration rows 129–130 of 130/)
  expect(state.api.start).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Start slice 3' }))
  expect(state.api.start).toHaveBeenCalledOnce()
  expect(state.api.start).toHaveBeenCalledWith({
    digest: 'slice-3',
    scope: {
      ...plan.scope,
      campaign: 'smoke',
      host: 'lab',
      cases: ['request'],
      slice: { number: 3, rows: 64 },
    },
  })
})

it('preserves the slice through changes of policy and filters until explicitly removing it', async () => {
  const user = userEvent.setup()
  const state = mount(sample().plan, { campaign_id: 'smoke' })
  vi.mocked(state.api.preview).mockImplementation(async (scope) => preview(scope))
  await user.click(screen.getByText(/Cases and filters/))
  await user.click(screen.getByRole('button', { name: 'Use a configuration slice' }))
  const rows = screen.getByLabelText('Rows per slice')
  await user.clear(rows)
  await user.type(rows, '32')
  await user.selectOptions(screen.getByLabelText('Test Host'), 'lab')
  await screen.findByText(/Configuration rows 1–32/)
  await user.selectOptions(screen.getByLabelText('Coverage'), 'pairwise')
  expect(screen.getByRole('alert').textContent).toContain('Pairwise')
  expect(screen.queryByText('Plan preview')).toBeNull()
  expect((rows as HTMLInputElement).value).toBe('32')
  await user.selectOptions(screen.getByLabelText('Coverage'), '')
  await screen.findByText(/Configuration rows 1–32/)
  await user.click(screen.getByRole('button', { name: 'Preview all matching rows' }))
  const button = screen.getByRole('button', {
    name: 'Start all matching rows',
  }) as HTMLButtonElement
  expect(button.disabled).toBe(true)
  await screen.findByText('Plan preview')
  expect(button.disabled).toBe(false)
  expect(state.api.preview).toHaveBeenLastCalledWith(
    { ...sample().plan.scope, host: 'lab' },
    expect.any(AbortSignal),
  )
  expect(state.api.start).not.toHaveBeenCalled()
})

it('never activates an old whole-grid response after switching to a slice', async () => {
  const user = userEvent.setup()
  const state = mount(sample().plan)
  let resolve!: (value: Plan) => void
  const pending = new Promise<Plan>((done) => {
    resolve = done
  })
  vi.mocked(state.api.preview)
    .mockImplementationOnce(() => pending)
    .mockImplementation(async (scope) => preview(scope))
  await waitFor(() => expect(state.api.preview).toHaveBeenCalledOnce())
  await user.click(screen.getByText(/Cases and filters/))
  await user.click(screen.getByRole('button', { name: 'Use a configuration slice' }))
  await screen.findByText(/Configuration rows 1–64/)
  resolve(preview(vi.mocked(state.api.preview).mock.calls[0][0]))
  await user.click(screen.getByRole('button', { name: 'Start slice 1' }))
  expect(state.api.start).toHaveBeenCalledWith(expect.objectContaining({ digest: 'slice-1' }))
})

it('blocks a too-large slice without inviting a broader launch', async () => {
  const user = userEvent.setup()
  const state = mount(sample().plan)
  vi.mocked(state.api.preview).mockImplementation(async (scope) => ({
    ...preview(scope),
    truncated: true,
    assignments: [],
  }))
  await user.click(await screen.findByRole('button', { name: 'Preview slice 1 with 64 rows' }))
  await screen.findByText(/Reduce Rows per slice/)
  expect(screen.queryByText(/No jobs match/)).toBeNull()
  expect(
    (screen.getByRole('button', { name: 'Start slice 1' }) as HTMLButtonElement).disabled,
  ).toBe(true)
  expect(state.api.start).not.toHaveBeenCalled()
})
