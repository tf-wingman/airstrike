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
  if (plan.definition.matrices) state.snapshot.definition = plan.definition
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

function matrixPlan() {
  const plan = sample().plan
  const variant = { host: 'lab', mode: 'safe' }
  plan.definition.dimensions = [
    { key: 'host', name: 'Host', values: ['lab'] },
    { key: 'mode', name: 'Mode', values: ['safe', 'fast', 'idle'] },
    { key: 'other', name: 'Unrelated', values: ['hidden'] },
  ]
  plan.definition.matrices = [
    {
      key: 'access',
      name: 'Read permissions',
      description: '',
      values: {},
      dimensions: ['host', 'mode'],
      columns: ['action:send'],
      variants: [
        { config: variant, cells: { 'action:send': 'required' } },
        { config: { ...variant, mode: 'fast' }, cells: { 'action:send': 'required' } },
        { config: { ...variant, mode: 'idle' }, cells: { 'action:send': 'off' } },
      ],
    },
  ]
  plan.assignments[0].config = variant
  plan.assignments[0].hosts = ['lab']
  return { plan, variant }
}

it('keeps the selected row and host fixed while narrowing the run by campaign', async () => {
  const user = userEvent.setup()
  const { plan, variant } = matrixPlan()
  const state = mount(plan, { matrix_id: 'access', variant })
  const scope = {
    ...plan.scope,
    campaign: '',
    matrix: 'access',
    host: 'lab',
    when: { mode: ['safe'], host: ['lab'] },
  }
  await screen.findByText('Plan preview')
  expect(state.api.preview).toHaveBeenCalledWith(scope, expect.any(AbortSignal))
  expect(screen.getByText('Read permissions')).toBeTruthy()
  expect(screen.getByText('One saved row')).toBeTruthy()
  expect(screen.getByText('safe')).toBeTruthy()
  expect(screen.queryByText('Entire Target')).toBeNull()
  expect((screen.getByLabelText('Test Host') as HTMLSelectElement).disabled).toBe(true)
  await user.click(screen.getByText('Cases and filters'))
  expect(screen.queryByLabelText('fast')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Use a configuration slice' })).toBeNull()
  await user.selectOptions(screen.getByLabelText('Campaign'), 'smoke')
  await screen.findByText('Plan preview')
  await user.click(screen.getByRole('button', { name: 'Start run' }))
  expect(state.api.start).toHaveBeenCalledWith({
    digest: plan.digest,
    scope: { ...scope, campaign: 'smoke' },
  })
})

it('limits matrix filters to ticked values and keeps the matrix pin on every request', async () => {
  const user = userEvent.setup()
  const { plan } = matrixPlan()
  const state = mount(plan, { matrix_id: 'access' })
  await screen.findByText('Plan preview')
  expect(screen.getByText('2 of 3 rows ticked')).toBeTruthy()
  expect(screen.queryByText('Entire Target')).toBeNull()
  await user.click(screen.getByText('Cases and filters'))
  expect(screen.queryByLabelText('hidden')).toBeNull()
  expect(screen.queryByLabelText('idle')).toBeNull()
  await user.click(screen.getByLabelText('safe'))
  await screen.findByText('Plan preview')
  await user.click(screen.getByRole('button', { name: 'Start run' }))
  expect(state.api.start).toHaveBeenCalledWith({
    digest: plan.digest,
    scope: {
      ...plan.scope,
      campaign: '',
      matrix: 'access',
      when: { mode: ['safe'] },
    },
  })
  expect(vi.mocked(state.api.preview).mock.calls.map(([scope]) => scope.matrix)).toEqual([
    'access',
    'access',
  ])
})

it.each([
  ['matrix', false],
  ['single row', true],
] as const)('refuses an out-of-row Host in a %s preview', async (_scope, exact) => {
  const { plan, variant } = matrixPlan()
  plan.assignments[0].hosts.push('other')
  const state = mount(plan, { matrix_id: 'access', variant: exact ? variant : undefined })
  expect((await screen.findByRole('alert')).textContent).toContain('outside the selected matrix')
  expect((screen.getByRole('button', { name: 'Start run' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  expect(state.api.start).not.toHaveBeenCalled()
})

it.each([
  ['removed row', { host: 'lab', mode: 'gone' }],
  ['unticked row', { host: 'lab', mode: 'idle' }],
  ['unknown host', { host: 'missing', mode: 'safe' }],
  ['incomplete row', { host: 'lab' }],
] as const)('prevents opening a broader launch on a stale %s', (_reason, variant) => {
  const { plan } = matrixPlan()
  const state = mount(plan, { matrix_id: 'access', variant })
  expect(screen.getByRole('alert').textContent).toMatch(/row|Host/)
  expect((screen.getByRole('button', { name: 'Start run' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  expect(state.api.preview).not.toHaveBeenCalled()
  expect(state.api.start).not.toHaveBeenCalled()
})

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
  expect(
    screen.getByText('Select critical expected behaviors and cases tagged “risk”.'),
  ).toBeTruthy()
  await user.selectOptions(screen.getByRole('combobox', { name: 'Coverage' }), 'pairwise')
  expect(
    screen.getByText('Cover feasible pairs of parameter values for each expected behavior.'),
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
