// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { preparedRun } from './__tests__/run'
import { CasesPage } from './CasesPage'

const run = preparedRun()
const recent = { ...run, cases: ['private'], hosts: ['runner'], scope: run.plan.scope }
const workspace = {
  snapshot: { definition: preparedRun().plan.definition },
  target: { id: 'target' },
  runs: [recent],
  hasOlderRuns: false,
  openRuns: [],
  loadOlderRuns: vi.fn(),
  revision: 2,
  route: {} as { id?: string; sub?: string },
  canWrite: true,
  bindings: [],
  latestRun: run,
  navigate: vi.fn(),
  notice: vi.fn(),
  saveDefinition: vi.fn(),
  ask: vi.fn(),
  launch: vi.fn(),
  api: { logs: vi.fn(), run: vi.fn(), productCases: vi.fn() },
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))
beforeEach(() => {
  workspace.route = {}
  workspace.hasOlderRuns = false
  workspace.runs = [recent]
  workspace.revision = 2
  workspace.saveDefinition.mockReset()
  workspace.latestRun = preparedRun()
  workspace.snapshot.definition = preparedRun().plan.definition
  workspace.canWrite = true
  workspace.api.logs.mockResolvedValue({
    entries: [
      {
        run_id: 'record',
        job_id: 'job',
        attempt_id: null,
        source: 'worker',
        level: 'info',
        message: 'Awaiting dispatch',
        step_key: 'step-1',
        sequence: 1,
        observed_at: '2026-01-01T12:00:00Z',
      },
    ],
    next: 1,
    more: false,
  })
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('limits case absence to loaded history and reveals matches when older pages arrive', async () => {
  const user = userEvent.setup()
  workspace.runs = Array.from({ length: 200 }, (_, index) => ({
    ...recent,
    id: 'run-' + index,
    cases: ['different-case'],
  }))
  workspace.hasOlderRuns = true
  const view = render(<CasesPage />)
  expect(screen.getByText('200 most recent runs loaded')).toBeTruthy()
  expect(screen.getByText('No recent run')).toBeTruthy()
  expect(screen.queryByText('Never')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Load older runs' }))
  workspace.route = { id: 'private' }
  view.rerender(<CasesPage />)
  await user.click(screen.getByRole('button', { name: 'History 0 shown' }))
  expect(screen.getByText('No recent run for this case')).toBeTruthy()
  expect(screen.queryByText('No runs for this case')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Load older runs' }))
  expect(workspace.loadOlderRuns).toHaveBeenCalledTimes(2)
  workspace.runs = [...workspace.runs, { ...recent, id: 'older' }]
  workspace.hasOlderRuns = false
  view.rerender(<CasesPage />)
  expect(screen.queryByRole('button', { name: 'Load older runs' })).toBeNull()
  expect(screen.getByRole('button', { name: 'History 1' })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: /older/ }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'private', 'older')
})

function namedPlan() {
  const { definition } = preparedRun().plan
  definition.matrices = [
    {
      key: 'reading',
      name: 'Read permissions',
      description: '',
      dimensions: ['mode'],
      values: {},
      columns: ['action:read'],
      variants: [{ config: { mode: 'safe' }, cells: { 'action:read': 'required' } }],
    },
  ]
  return definition
}

it.each([true, false])(
  'pages product links and binds a specific cell only when unique (%s)',
  async (unique) => {
    workspace.api.productCases.mockClear()
    const user = userEvent.setup()
    const definition = namedPlan()
    const matrix = definition.matrices![0]
    matrix.product = { default: 'required' }
    matrix.variants = []
    workspace.snapshot.definition = definition
    workspace.route = { sub: JSON.stringify({ matrix: 'reading' }) }
    const link = {
      matrix: 'reading',
      case: 'private',
      behavior: 'denied',
      config: unique ? { mode: 'safe' } : undefined,
    }
    workspace.api.productCases
      .mockResolvedValueOnce({ revision: 2, offset: 0, next_offset: 1, links: [] })
      .mockResolvedValueOnce({ revision: 2, offset: 1, links: [link] })
      .mockResolvedValueOnce({ revision: 2, offset: 0, links: [link] })
    const view = render(<CasesPage />)
    expect(await screen.findByRole('button', { name: 'Read permissions' })).toBeTruthy()
    expect(workspace.api.productCases.mock.calls[1][0]).toEqual({
      revision: 2,
      matrix: 'reading',
      case: '',
      offset: 1,
    })
    workspace.route = { id: 'private' }
    view.rerender(<CasesPage />)
    await user.click(await screen.findByRole('button', { name: 'Denies access' }))
    expect(workspace.api.productCases.mock.calls[2][0]).toEqual({
      revision: 2,
      matrix: '',
      case: 'private',
      offset: 0,
    })
    const [page, , linkText] = workspace.navigate.mock.lastCall!
    expect(page).toBe('matrix')
    expect(JSON.parse(linkText)).toEqual({
      matrix: 'reading',
      behavior: 'denied',
      ...(unique ? { configuration: { mode: 'safe' } } : {}),
    })
  },
)

it('lists enabled cases first and filters by named matrix including disabled cases', async () => {
  const user = userEvent.setup()
  const definition = namedPlan()
  const first = definition.cases[0]
  definition.cases.unshift(
    { ...first, name: 'Offline replay', key: 'offline', disabled: true },
    { ...first, name: 'Unrelated', key: 'unrelated', disabled: true, steps: [] },
  )
  workspace.snapshot.definition = definition
  const view = render(<CasesPage />)
  expect(screen.getByRole('heading', { name: 'Test Cases' })).toBeTruthy()
  expect(screen.getByRole('option', { name: 'No assertions' })).toBeTruthy()
  const table = screen.getByRole('table', { name: 'Test Cases' })
  const rows = within(table).getAllByRole('row')
  expect(rows[1].textContent).toContain(first.name)
  expect(within(rows[1]).getByRole('button', { name: 'Read permissions' })).toBeTruthy()
  expect(screen.getByText('Unlinked')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Filter by Spec Matrix'), 'reading')
  const matrix = JSON.stringify({ matrix: 'reading' })
  expect(workspace.navigate).toHaveBeenCalledWith('cases', undefined, matrix)
  workspace.route = { sub: matrix }
  view.rerender(<CasesPage />)
  expect(screen.queryByText('Unrelated')).toBeNull()
  expect(
    (screen.getByLabelText('Start run for Offline replay') as HTMLButtonElement).disabled,
  ).toBe(true)
  await user.click(screen.getAllByRole('button', { name: 'Read permissions' })[0])
  expect(workspace.navigate).toHaveBeenLastCalledWith('matrix', undefined, matrix)
})

it('keeps a cell filter traceable and rejects links to removed matrices', async () => {
  const user = userEvent.setup()
  const definition = namedPlan()
  workspace.snapshot.definition = definition
  const cell = JSON.stringify({
    matrix: 'reading',
    behavior: 'denied',
    configuration: { mode: 'safe' },
  })
  workspace.route = { sub: cell }
  const view = render(<CasesPage />)
  await user.click(screen.getByRole('button', { name: 'Denies access · mode=safe' }))
  expect(workspace.navigate).toHaveBeenCalledWith('matrix', undefined, cell)
  await user.click(screen.getByRole('button', { name: 'All cases in this matrix' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'cases',
    undefined,
    JSON.stringify({ matrix: 'reading' }),
  )
  workspace.snapshot.definition = { ...definition, matrices: [] }
  view.rerender(<CasesPage />)
  expect(screen.getByText('Invalid case link')).toBeTruthy()
})

it('returns from an executable step to its exact working requirement', async () => {
  const user = userEvent.setup()
  workspace.snapshot.definition = namedPlan()
  workspace.route = { id: 'private' }
  render(<CasesPage />)
  await user.click(screen.getByRole('button', { name: 'Denies access' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'matrix',
    undefined,
    JSON.stringify({ matrix: 'reading', behavior: 'denied', configuration: { mode: 'safe' } }),
  )
})

it('selects the working case or its frozen job in chat without leaving the page', async () => {
  const user = userEvent.setup()
  workspace.snapshot.definition.cases[0].disabled = true
  workspace.route = { id: 'private' }
  const view = render(<CasesPage />)
  const ask = () => user.click(screen.getByRole('button', { name: 'Ask in chat' }))
  const reference = {
    target_id: 'target',
    revision: 2,
    page: 'cases',
    kind: 'case',
    key: 'private',
    enabled: false,
    column: '',
    config: {},
    dirty: false,
  }
  await ask()
  expect(pick).toHaveBeenCalledWith(reference)
  workspace.route = { id: 'private', sub: 'record' }
  view.rerender(<CasesPage />)
  await ask()
  expect(pick).toHaveBeenLastCalledWith({
    ...reference,
    enabled: true,
    run_id: 'record',
    job_id: 'job',
  })
  await user.click(screen.getByRole('button', { name: 'Definition' }))
  await ask()
  expect(pick).toHaveBeenLastCalledWith({ ...reference, enabled: true, run_id: 'record' })
  expect(workspace.navigate).not.toHaveBeenCalled()
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it('shows the intent of each assertion and keeps its exact rule with technical inputs', async () => {
  const user = userEvent.setup()
  const definition = namedPlan()
  definition.behaviors[0].description = 'Reject reads by anonymous users.'
  definition.cases[0].steps[0].timeout_ms = 900000
  workspace.snapshot.definition = definition
  workspace.route = { id: 'private' }
  render(<CasesPage />)
  expect(screen.getByText(/Timeout 15m 0s/)).toBeTruthy()
  expect(screen.getByText('Reject reads by anonymous users.').closest('details')).toBeNull()
  const rules = screen.getByText('Exit code equals "1"').closest('details')
  expect(rules?.open).toBe(false)
  await user.click(screen.getByText('Task inputs and assertion rules'))
  expect(rules?.open).toBe(true)
})

it('looks up the planned command in the frozen case and exposes the full map read-only', async () => {
  const user = userEvent.setup()
  const { definition } = workspace.latestRun.plan
  definition.dimensions[0].values.push('fast')
  definition.cases[0].steps[0].task = {
    kind: 'command_map',
    routes: [
      { command: 'read-fast', when: { mode: ['fast'] } },
      { command: 'read-safe', when: { mode: ['safe'] } },
    ],
  }
  workspace.route = { id: 'private', sub: 'record' }
  render(<CasesPage />)
  expect(screen.getByText('read-safe')).toBeTruthy()
  expect(screen.queryByText('read-fast')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Definition' }))
  await user.click(screen.getByText('2 command routes'))
  const routes = within(screen.getByRole('region', { name: 'Command routes' }))
  expect(routes.getByText('read-fast')).toBeTruthy()
  expect(routes.getByText('mode = safe')).toBeTruthy()
  expect(routes.queryByRole('button', { name: /Edit route/ })).toBeNull()
})

it('opens a frozen disabled case on its definition when no job was scheduled', async () => {
  const user = userEvent.setup()
  const definition = namedPlan()
  definition.cases[0].disabled = true
  workspace.latestRun.plan.definition = definition
  workspace.latestRun.plan.assignments = []
  workspace.latestRun.jobs = []
  workspace.route = { id: 'private', sub: 'record' }
  render(<CasesPage />)
  expect(screen.getByText('This case had no jobs in this run.')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Execution' })).toBeNull()
  expect(screen.getByRole('button', { name: 'Denies access' })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Read permissions' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'matrix',
    'record',
    JSON.stringify({ matrix: 'reading' }),
  )
})

it('uses the exact frozen assignment when an expected behavior is shared by several configurations', async () => {
  const user = userEvent.setup()
  const definition = namedPlan()
  definition.dimensions[0].values.push('fast')
  definition.matrices![0].variants.push({
    config: { mode: 'fast' },
    cells: { 'action:read': 'required' },
  })
  definition.matrices!.push({
    ...definition.matrices![0],
    key: 'other',
    name: 'Unticked in this table',
    variants: [{ config: { mode: 'safe' }, cells: { 'action:read': 'off' } }],
  })
  workspace.latestRun.plan.definition = definition
  workspace.route = { id: 'private', sub: 'record' }
  render(<CasesPage />)
  expect(screen.queryByText('Unticked in this table')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Read permissions' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'matrix',
    'record',
    JSON.stringify({ matrix: 'reading', behavior: 'denied', configuration: { mode: 'safe' } }),
  )
})

it('opens a frozen case outside loaded history and reconciles its row exactly once', async () => {
  const user = userEvent.setup()
  const old = { ...run, id: 'older' }
  workspace.route = { id: 'private', sub: old.id }
  workspace.hasOlderRuns = true
  workspace.api.run.mockResolvedValue(old)
  const view = render(<CasesPage />)
  expect(await screen.findByText('Verified refusal')).toBeTruthy()
  expect(workspace.api.run).toHaveBeenCalledWith(old.id, expect.any(AbortSignal))
  await user.click(screen.getByRole('button', { name: 'History 2 shown' }))
  expect(screen.getByText('Opened directly')).toBeTruthy()
  workspace.runs = [recent, { ...recent, id: old.id }]
  workspace.hasOlderRuns = false
  view.rerender(<CasesPage />)
  expect(screen.queryByText('Opened directly')).toBeNull()
  expect(screen.getByRole('button', { name: 'History 2' })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: /older/ }))
  expect(screen.getByText('Verified refusal')).toBeTruthy()
  expect(workspace.loadOlderRuns).not.toHaveBeenCalled()
})

it.each(['private', '~new'])('preserves a stale %s draft if its source is removed', async (id) => {
  const user = userEvent.setup()
  workspace.route = { id, sub: id === '~new' ? 'denied' : undefined }
  const view = render(<CasesPage />)
  if (id !== '~new') await user.click(screen.getByRole('button', { name: 'Edit' }))
  const name = screen.getByLabelText('Name') as HTMLInputElement
  await user.clear(name)
  await user.type(name, 'Keep my changes')
  workspace.revision++
  workspace.snapshot.definition = {
    ...workspace.snapshot.definition,
    cases: [],
    behaviors: [],
    actions: [],
  }
  view.rerender(<CasesPage />)
  expect((screen.getByLabelText('Name') as HTMLInputElement).value).toBe('Keep my changes')
  expect(screen.getByText(/target changed/)).toBeTruthy()
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it('finishes a removal when the new snapshot arrives before the save acknowledgement', async () => {
  const user = userEvent.setup()
  workspace.route = { id: 'private' }
  const view = render(<CasesPage />)
  workspace.saveDefinition.mockImplementation(async () => {
    workspace.snapshot.definition = { ...workspace.snapshot.definition, cases: [] }
    workspace.revision++
    view.rerender(<CasesPage />)
  })
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.click(screen.getByRole('button', { name: 'Remove' }))
  await user.click(screen.getByRole('button', { name: 'Remove test case' }))
  expect(workspace.notice).toHaveBeenCalledWith('Test case removed.')
  expect(workspace.navigate).toHaveBeenCalledWith('cases', undefined)
})

it('launches only the chosen case and finds historical definitions without reading every run', async () => {
  const user = userEvent.setup()
  const view = render(<CasesPage />)
  expect(screen.getByText(/1 step · 1 assertion · 1 trial/)).toBeTruthy()
  await user.click(screen.getByLabelText('Start run for Private resource'))
  expect(workspace.launch).toHaveBeenCalledWith({ case_id: 'private' })
  await user.click(screen.getByRole('button', { name: 'Private resource' }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'private')
  workspace.route = { id: 'private' }
  view.rerender(<CasesPage />)
  await user.click(screen.getByRole('button', { name: /History 1/ }))
  await user.click(screen.getByRole('button', { name: /record/ }))
  expect(workspace.navigate).toHaveBeenLastCalledWith('cases', 'private', 'record')
  expect(workspace.api.run).not.toHaveBeenCalled()
})

it('displays the selected frozen case, compares the live revision and scopes logs to its job', async () => {
  const user = userEvent.setup()
  workspace.route = { id: 'private', sub: 'record' }
  workspace.snapshot.definition.cases[0].name = 'Renamed case'
  render(<CasesPage />)
  expect(screen.getByRole('heading', { name: 'Private resource' })).toBeTruthy()
  expect(screen.getByText('Verified refusal')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Edit' })).toBeNull()
  expect(workspace.api.logs).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'View logs' }))
  expect(await screen.findByText('Awaiting dispatch')).toBeTruthy()
  expect(workspace.api.logs).toHaveBeenCalledWith(
    'record',
    expect.objectContaining({ job_id: 'job' }),
    expect.any(AbortSignal),
  )
  await user.click(screen.getByRole('button', { name: 'Open job' }))
  expect(workspace.navigate).toHaveBeenCalledWith('runs', 'record', 'job')
  await user.click(screen.getByRole('button', { name: 'Compare' }))
  expect(screen.getByText('1 changed field')).toBeTruthy()
  expect(screen.getByText('"Renamed case"')).toBeTruthy()
  expect(workspace.ask).not.toHaveBeenCalled()
})

it('labels changed fields in the case comparison without renaming the stored data', async () => {
  const user = userEvent.setup()
  workspace.route = { id: 'private', sub: 'record' }
  const { definition } = workspace.snapshot
  definition.actions[0].name = 'Open'
  definition.behaviors[0].name = 'Denied'
  definition.cases[0].labels = { os: 'linux' }
  render(<CasesPage />)
  await user.click(screen.getByRole('button', { name: 'Compare' }))
  for (const name of ['Operations', 'Expected behaviors', 'Required capabilities']) {
    expect(screen.getByText(name, { selector: 'summary' })).toBeTruthy()
  }
  expect(definition.cases[0].labels).toEqual({ os: 'linux' })
})

it('preselects an expected behavior with the exact configuration or explains stale links', async () => {
  const context = JSON.stringify({ behavior: 'denied', configuration: { mode: 'safe' } })
  workspace.route = { id: '~new', sub: context }
  const view = render(<CasesPage />)
  expect((screen.getByLabelText('safe') as HTMLInputElement).checked).toBe(true)
  expect(
    (screen.getByRole('checkbox', { name: /Denies access/ }) as HTMLInputElement).checked,
  ).toBe(true)
  workspace.route = { id: '~new', sub: context.replace('safe', 'missing') }
  view.rerender(<CasesPage />)
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(screen.getByText(/selection is no longer available/)).toBeTruthy()
})

it('distinguishes critical expectations from the case threshold and explains exclusive claims', () => {
  workspace.route = { id: 'private' }
  const definition = workspace.snapshot.definition
  definition.behaviors[0].critical = true
  Object.assign(definition.cases[0], { trials: 5, min_pass: 3, exclusive: true })
  render(<CasesPage />)
  expect(
    screen.getByText('3 of 5 trials · Critical expected behaviors require every trial'),
  ).toBeTruthy()
  expect(screen.getByText(/Exclusive host and claimed resources/)).toBeTruthy()
  expect(screen.getByText(/Refuse · Exit code equals "1" · Critical/)).toBeTruthy()
})

it('shows when a narrow assignment leaves an agent driver out of its planned steps', () => {
  workspace.route = { id: 'private', sub: 'record' }
  const { steps } = workspace.latestRun.plan.definition.cases[0]
  steps.push({
    ...steps[0],
    key: 'optional',
    name: 'Review output',
    behaviors: [],
    task: { kind: 'agent', agent: 'driver', goal: 'Review', rationale: 'Needs judgment' },
  })
  render(<CasesPage />)
  expect(screen.getByText('1 of 2 steps planned for this configuration')).toBeTruthy()
  expect(screen.getByText('Review output · Agent driver · Omitted')).toBeTruthy()
  expect(screen.getByText('step-1 · Bound command · Planned')).toBeTruthy()
})

it('follows the exact frozen assignment across configuration changes and rejects broken links', async () => {
  const user = userEvent.setup()
  const { plan, jobs } = workspace.latestRun
  plan.assignments.unshift({
    ...plan.assignments[0],
    key: 'other',
    config: { mode: 'fast' },
    checks: [],
  })
  jobs.unshift({ ...jobs[0], id: 'other-job', assignment_key: 'other', host: 'runner-2' })
  workspace.route = {
    id: 'private',
    sub: JSON.stringify({ run: 'record', assignment: 'assignment' }),
  }
  const view = render(<CasesPage />)
  const picker = screen.getByLabelText('Case configuration and host') as HTMLSelectElement
  expect(picker.value).toBe('assignment')
  await user.click(screen.getByRole('button', { name: 'Open job' }))
  expect(workspace.navigate).toHaveBeenCalledWith('runs', 'record', 'job')
  await user.selectOptions(picker, 'other')
  expect(workspace.navigate).toHaveBeenLastCalledWith(
    'cases',
    'private',
    JSON.stringify({ run: 'record', assignment: 'other' }),
  )
  workspace.route.sub = JSON.stringify({ run: 'record', assignment: 'wrong-case' })
  view.rerender(<CasesPage />)
  expect(screen.getByText(/assignment is unavailable/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Open job' })).toBeNull()
  workspace.route.sub = '{"run":"record","assignment":2}'
  view.rerender(<CasesPage />)
  expect(screen.getByText('Invalid case link')).toBeTruthy()
})

it('puts the execution host first and retains a requested host while waiting for assignment', () => {
  const { plan } = workspace.latestRun
  plan.assignments[0].config = { mode: 'safe', host: 'runner' }
  plan.assignments.push({
    ...plan.assignments[0],
    key: 'waiting',
    config: { mode: 'safe', host: 'runner-2' },
  })
  workspace.route = { id: 'private', sub: 'record' }
  render(<CasesPage />)
  expect(screen.getByRole('option', { name: 'runner · mode=safe' })).toBeTruthy()
  expect(
    screen.getByRole('option', { name: 'Unassigned · host=runner-2 · mode=safe' }),
  ).toBeTruthy()
})
