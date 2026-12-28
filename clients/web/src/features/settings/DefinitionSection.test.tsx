// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { Access } from '../../generated'
import { WorkspaceContext } from '../../workspace'
import { SettingsPage } from './index'
import { fixture } from './fixture'

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

function mount(access: Access = 'owner') {
  const workspace = fixture({ access })
  workspace.route.id = 'definition'
  render(
    <WorkspaceContext.Provider value={workspace}>
      <SettingsPage />
    </WorkspaceContext.Provider>,
  )
  return workspace
}

it('loads a selected JSON file locally and saves only after explicit review', async () => {
  const user = userEvent.setup()
  const workspace = mount()
  const partial = '{"agents":[]}'
  await user.upload(
    screen.getByLabelText('Definition file'),
    new File([partial], 'definition.json', { type: 'application/json' }),
  )
  expect(((await screen.findByLabelText('Definition JSON')) as HTMLTextAreaElement).value).toBe(
    partial,
  )
  await user.click(screen.getByRole('button', { name: 'Review changes' }))
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  expect(screen.getByText('Removed')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(workspace.saveDefinition).toHaveBeenCalledWith(
    { ...workspace.snapshot.definition, agents: [] },
    'Import Target definition',
    3,
  )
})

it('preserves raw drafts after errors and while moving back from review', async () => {
  const user = userEvent.setup()
  const workspace = mount()
  await user.click(screen.getByRole('button', { name: 'Edit JSON' }))
  const editor = screen.getByLabelText('Definition JSON')
  const raw = '{"agents":[]}'
  fireEvent.change(editor, { target: { value: '{"agents":null}' } })
  await user.click(screen.getByRole('button', { name: 'Review changes' }))
  expect(screen.getByRole('alert').textContent).toContain('array')
  fireEvent.change(editor, { target: { value: raw } })
  await user.click(screen.getByRole('button', { name: 'Review changes' }))
  await user.click(screen.getByRole('button', { name: 'Back' }))
  expect((screen.getByLabelText('Definition JSON') as HTMLTextAreaElement).value).toBe(raw)
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it('exports only the selected definition and keeps viewers read-only', async () => {
  const workspace = mount('viewer')
  const createObjectURL = vi.fn().mockReturnValue('blob:example')
  const revokeObjectURL = vi.fn()
  vi.stubGlobal('URL', { createObjectURL, revokeObjectURL })
  const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
  expect(screen.queryByRole('button', { name: 'Edit JSON' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Import JSON' })).toBeNull()
  vi.useFakeTimers()
  fireEvent.click(screen.getByRole('button', { name: 'Export JSON' }))
  expect(click).toHaveBeenCalledOnce()
  vi.advanceTimersByTime(1000)
  expect(revokeObjectURL).toHaveBeenCalledWith('blob:example')
  vi.useRealTimers()
  const output: Blob = createObjectURL.mock.calls[0][0]
  expect(JSON.parse(await output.text())).toEqual(workspace.snapshot.definition)
})
