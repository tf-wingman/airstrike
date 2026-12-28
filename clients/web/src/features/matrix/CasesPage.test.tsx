// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { preparedRun } from './__tests__/run'
import { CasesPage } from './CasesPage'

const run = preparedRun()
const workspace = {
  snapshot: { definition: preparedRun().plan.definition },
  target: { id: 'target' },
  runs: [{ ...run, cases: ['private'], hosts: ['runner'], scope: run.plan.scope }],
  revision: 2,
  route: {} as { id?: string; sub?: string },
  canWrite: true,
  bindings: [],
  latestRun: run,
  navigate: vi.fn(),
  ask: vi.fn(),
  launch: vi.fn(),
  api: { logs: vi.fn(), run: vi.fn() },
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
beforeEach(() => {
  workspace.route = {}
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

it('launches only the chosen case and finds historical definitions without reading every run', async () => {
  const user = userEvent.setup()
  const view = render(<CasesPage />)
  expect(screen.getByText(/1 step · 1 check · 1 trial/)).toBeTruthy()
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

it('preselects a behavior with the exact configuration or explains stale links', async () => {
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
  expect(screen.getByText('3 of 5 trials · Critical behaviors require every trial')).toBeTruthy()
  expect(screen.getByText(/Exclusive host and claimed resources/)).toBeTruthy()
  expect(screen.getByText(/Refuse · Exit code equals "1" · Critical/)).toBeTruthy()
})
