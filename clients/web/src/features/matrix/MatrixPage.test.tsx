// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { preparedRun } from './__tests__/run'
import { MatrixPage } from './MatrixPage'

const run = preparedRun()
const workspace = {
  target: { id: 'target' },
  revision: 2,
  snapshot: { definition: run.plan.definition },
  latestRun: run,
  runs: [run],
  canWrite: true,
  stale: false,
  route: {} as { id?: string; sub?: string },
  navigate: vi.fn(),
  api: { preview: vi.fn(), run: vi.fn() },
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
beforeEach(() => {
  workspace.route = {}
  workspace.canWrite = true
  workspace.snapshot.definition = run.plan.definition
  workspace.api.preview.mockReset().mockResolvedValue({ ...run.plan, revision: 2 })
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('shows working coverage and switches to the selected frozen run without relabeling its outcomes', async () => {
  const user = userEvent.setup()
  const view = render(<MatrixPage />)
  await user.click(await screen.findByRole('button', { name: /Read · mode=safe · Mapped/ }))
  expect(workspace.navigate).toHaveBeenLastCalledWith(
    'matrix',
    undefined,
    JSON.stringify({ action: 'read', configuration: { mode: 'safe' } }),
  )
  await user.click(screen.getByRole('button', { name: 'Latest run' }))
  expect(workspace.navigate).toHaveBeenLastCalledWith('matrix', run.id)
  workspace.route = { id: run.id, sub: 'denied' }
  workspace.snapshot.definition = { ...run.plan.definition, behaviors: [] }
  view.rerender(<MatrixPage />)
  expect(screen.getByRole('dialog', { name: 'Denies access' })).toBeTruthy()
  expect(screen.getByText('Pass · Verified refusal')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Add action' })).toBeNull()
  expect(workspace.api.preview).toHaveBeenCalledTimes(1)
  expect(workspace.api.run).not.toHaveBeenCalled()
})

it('does not apply a preview to another revision', async () => {
  const user = userEvent.setup()
  workspace.api.preview.mockResolvedValueOnce(run.plan)
  render(<MatrixPage />)
  expect((await screen.findByRole('alert')).textContent).toContain('target changed')
  expect(screen.queryByRole('table')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Try again' }))
  expect(await screen.findByRole('table', { name: 'Working coverage' })).toBeTruthy()
})

it('keeps all rules inspectable with authoring disabled for viewers', async () => {
  const user = userEvent.setup()
  workspace.canWrite = false
  render(<MatrixPage />)
  await user.click(screen.getByRole('button', { name: /Behaviors 1/ }))
  expect(screen.getByText('Denies access')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Edit Denies access' })).toBeNull()
  expect((screen.getByRole('button', { name: 'Add behavior' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  expect(screen.getByText(/operator access/)).toBeTruthy()
})

it('starts from an empty declaration without requesting a plan', async () => {
  const user = userEvent.setup()
  workspace.snapshot.definition = { ...run.plan.definition, actions: [], behaviors: [], cases: [] }
  render(<MatrixPage />)
  await user.click(screen.getByRole('button', { name: 'Add action' }))
  expect(screen.getByRole('dialog', { name: 'Add action' })).toBeTruthy()
  expect(workspace.api.preview).not.toHaveBeenCalled()
})

it('previews actions without rules and offers an editor for the exact gap', async () => {
  const user = userEvent.setup()
  const definition = { ...run.plan.definition, behaviors: [], cases: [] }
  workspace.snapshot.definition = definition
  workspace.route = { sub: JSON.stringify({ action: 'read', configuration: { mode: 'safe' } }) }
  workspace.api.preview.mockResolvedValueOnce({
    ...run.plan,
    definition,
    revision: 2,
    assignments: [],
    obligations: [
      {
        ...run.plan.obligations[0],
        behavior: '',
        checks: [],
        disposition: 'unspecified',
        reason: 'No behavior declared for this action',
      },
    ],
  })
  render(<MatrixPage />)
  await user.click(
    await screen.findByRole('button', { name: 'Add behavior for this configuration' }),
  )
  expect((screen.getByLabelText('Action') as HTMLSelectElement).value).toBe('read')
  expect((screen.getByLabelText('safe') as HTMLInputElement).checked).toBe(true)
})
