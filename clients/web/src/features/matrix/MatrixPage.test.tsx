// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { preparedRun } from './__tests__/run'
import { MatrixPage } from './MatrixPage'
import { readLink } from './Scope'

it('resolves named tables and exact cell links without mixing legacy run filters', () => {
  const cell = { matrix: 'edits', behavior: 'saved', configuration: { role: 'owner' } }
  expect(readLink('{"matrix":"edits"}')).toEqual({ matrix: 'edits' })
  expect(readLink(JSON.stringify(cell))).toEqual({ matrix: 'edits', selection: cell })
  expect(readLink('{"matrix":""}')).toBeNull()
  expect(readLink('{"matrix":"edits","scope":{"cases":[],"behaviors":[],"when":{}}}')).toBeNull()
})

const run = preparedRun()
const workspace = {
  target: { id: 'target' },
  revision: 2,
  snapshot: { definition: run.plan.definition },
  latestRun: run,
  runs: [run],
  hasOlderRuns: false,
  openRuns: [],
  loadOlderRuns: vi.fn(),
  canWrite: true,
  stale: false,
  route: {} as { id?: string; sub?: string },
  navigate: vi.fn(),
  api: { preview: vi.fn(), run: vi.fn() },
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
beforeEach(() => {
  workspace.route = {}
  workspace.hasOlderRuns = false
  workspace.runs = [run]
  workspace.canWrite = true
  workspace.snapshot.definition = run.plan.definition
  workspace.api.preview.mockReset().mockResolvedValue({ ...run.plan, revision: 2 })
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('keeps a directly linked frozen run selected across history pages', async () => {
  const user = userEvent.setup()
  const old = { ...run, id: 'older' }
  workspace.route = { id: old.id }
  workspace.hasOlderRuns = true
  workspace.api.run.mockResolvedValue(old)
  const view = render(<MatrixPage />)
  expect(await screen.findByRole('table', { name: 'Frozen results' })).toBeTruthy()
  expect(workspace.api.run).toHaveBeenCalledWith(old.id, expect.any(AbortSignal))
  const picker = screen.getByLabelText('Matrix revision') as HTMLSelectElement
  expect(picker.value).toBe(old.id)
  expect(workspace.api.preview).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Load older runs' }))
  expect(workspace.loadOlderRuns).toHaveBeenCalledTimes(1)
  workspace.runs = [run, old]
  workspace.hasOlderRuns = false
  view.rerender(<MatrixPage />)
  expect(screen.queryByRole('button', { name: 'Load older runs' })).toBeNull()
  expect(picker.value).toBe(old.id)
  expect(screen.getAllByRole('option', { name: /Run older/ })).toHaveLength(1)
  await user.click(screen.getByRole('button', { name: 'Open run' }))
  expect(workspace.navigate).toHaveBeenCalledWith('runs', old.id)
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
  expect(screen.queryByRole('button', { name: 'Add operation' })).toBeNull()
  expect(workspace.api.preview).toHaveBeenCalledTimes(1)
  expect(workspace.api.run).not.toHaveBeenCalled()
})

it('points to numbered launches when a working matrix preview is incomplete', async () => {
  workspace.api.preview.mockResolvedValueOnce({ ...run.plan, revision: 2, truncated: true })
  render(<MatrixPage />)
  expect(await screen.findByText(/one configuration slice in Start run/)).toBeTruthy()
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
  await user.click(screen.getByRole('button', { name: /Expected behaviors 1/ }))
  expect(screen.getByText('Denies access')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Edit Denies access' })).toBeNull()
  expect(
    (screen.getByRole('button', { name: 'Add expected behavior' }) as HTMLButtonElement).disabled,
  ).toBe(true)
  expect(screen.getByText(/operator access/)).toBeTruthy()
})

it('names shared rules consistently in tabs, tables and filters', async () => {
  const user = userEvent.setup()
  render(<MatrixPage />)
  expect(screen.getByRole('heading', { name: 'Spec Matrices' })).toBeTruthy()
  for (const label of ['Operations', 'Parameters', 'Expected behaviors']) {
    await user.click(screen.getByRole('button', { name: label + ' 1' }))
    expect(screen.getByRole('table', { name: label })).toBeTruthy()
    await user.type(screen.getByPlaceholderText('Filter ' + label.toLowerCase() + '…'), 'absent')
    expect(screen.getByText('No matching ' + label.toLowerCase())).toBeTruthy()
  }
})

it('starts from an empty declaration without requesting a plan', async () => {
  const user = userEvent.setup()
  workspace.snapshot.definition = { ...run.plan.definition, actions: [], behaviors: [], cases: [] }
  render(<MatrixPage />)
  await user.click(screen.getByRole('button', { name: 'Add operation' }))
  expect(screen.getByRole('dialog', { name: 'Add operation' })).toBeTruthy()
  expect(workspace.api.preview).not.toHaveBeenCalled()
})

it('previews operations without rules and offers an editor for the exact gap', async () => {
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
    await screen.findByRole('button', { name: 'Add expected behavior for this configuration' }),
  )
  expect((screen.getByLabelText('Operation') as HTMLSelectElement).value).toBe('read')
  expect((screen.getByLabelText('safe') as HTMLInputElement).checked).toBe(true)
})

it('narrows the server preview, retains controls through case navigation and restores the link', async () => {
  const user = userEvent.setup()
  const view = render(<MatrixPage />)
  await user.click(screen.getByRole('button', { name: 'Scope' }))
  await user.click(screen.getByLabelText('safe'))
  await user.click(screen.getByRole('button', { name: 'Apply scope' }))
  const scope = { cases: [], behaviors: [], when: { mode: ['safe'] } }
  expect(workspace.navigate).toHaveBeenLastCalledWith(
    'matrix',
    undefined,
    JSON.stringify({ scope }),
  )
  workspace.route = { sub: JSON.stringify({ scope }) }
  view.rerender(<MatrixPage />)
  await user.selectOptions(await screen.findByLabelText('Group columns'), 'behavior')
  expect(workspace.api.preview).toHaveBeenLastCalledWith(
    expect.objectContaining(scope),
    expect.any(AbortSignal),
  )
  await user.type(screen.getByRole('searchbox'), 'safe')
  await user.click(screen.getByRole('button', { name: /Denies access · mode=safe · Mapped/ }))
  const link = workspace.navigate.mock.calls.at(-1)?.[2]
  expect(JSON.parse(link)).toMatchObject({ scope, view: { axis: 'behavior', query: 'safe' } })
  view.unmount()
  workspace.route = { sub: link }
  render(<MatrixPage />)
  expect(await screen.findByRole('dialog', { name: 'Denies access' })).toBeTruthy()
  expect((screen.getByRole('searchbox') as HTMLInputElement).value).toBe('safe')
  expect((screen.getByLabelText('Group columns') as HTMLSelectElement).value).toBe('behavior')
  await user.click(screen.getByRole('button', { name: 'Done' }))
  expect(workspace.navigate).toHaveBeenLastCalledWith(
    'matrix',
    undefined,
    JSON.stringify({ scope }),
  )
})

it('rejects malformed link controls before requesting a different scope', () => {
  workspace.route = { sub: JSON.stringify({ behavior: 'denied', view: { axis: 'invalid' } }) }
  render(<MatrixPage />)
  expect(screen.getByText('Invalid matrix link')).toBeTruthy()
  expect(workspace.api.preview).not.toHaveBeenCalled()
})
