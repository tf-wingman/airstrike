// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { sample, summary } from '../execution/tests/run'
import { SettingsPage } from './index'
import { fixture } from './fixture'

afterEach(cleanup)

it('warns before archiving when a stopped run predates loaded history', async () => {
  const user = userEvent.setup()
  const workspace = fixture()
  workspace.openRuns = [{ ...summary(sample('paused')), finished_at: null, status: 'stopped' }]
  workspace.hasOlderRuns = true
  render(
    <WorkspaceContext.Provider value={workspace}>
      <SettingsPage />
    </WorkspaceContext.Provider>,
  )
  await user.click(screen.getByRole('button', { name: 'Archive Target' }))
  expect(screen.getByText(/Unfinished runs \(1\)/)).toBeTruthy()
  expect(workspace.api.update).not.toHaveBeenCalled()
})

it('sends metadata with the captured revision and without access fields', async () => {
  const user = userEvent.setup()
  const workspace = fixture()
  render(
    <WorkspaceContext.Provider value={workspace}>
      <SettingsPage />
    </WorkspaceContext.Provider>,
  )
  await user.click(screen.getByRole('button', { name: 'Edit details' }))
  await user.type(screen.getByLabelText('Source revision'), '.1')
  await user.click(screen.getByRole('button', { name: 'Save details' }))
  expect(workspace.api.update).toHaveBeenCalledWith({
    revision: 3,
    source_revision: 'v3.1',
    name: 'Example',
    source: 'example',
    description: 'Test project',
    archived: false,
  })
  expect(workspace.refresh).toHaveBeenCalledOnce()
})

it('prevents stale edits without losing the draft', async () => {
  const user = userEvent.setup()
  const workspace = fixture()
  const { rerender } = render(
    <WorkspaceContext.Provider value={workspace}>
      <SettingsPage />
    </WorkspaceContext.Provider>,
  )
  await user.click(screen.getByRole('button', { name: 'Edit details' }))
  await user.type(screen.getByLabelText('Target name'), ' with edits')
  const revised = fixture({ revision: 4 })
  rerender(
    <WorkspaceContext.Provider value={revised}>
      <SettingsPage />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByDisplayValue('Example with edits')).toBeTruthy()
  expect(screen.getByText(/This Target changed/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save details' }))
  expect(revised.api.update).not.toHaveBeenCalled()
})

it.each([false, true])(
  'asks for confirmation before changing archive state from %s',
  async (archived) => {
    const user = userEvent.setup()
    const workspace = fixture({ archived })
    const label = archived ? 'Restore Target' : 'Archive Target'
    render(
      <WorkspaceContext.Provider value={workspace}>
        <SettingsPage />
      </WorkspaceContext.Provider>,
    )
    await user.click(screen.getByRole('button', { name: label }))
    expect(workspace.api.update).not.toHaveBeenCalled()
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: label }))
    expect(workspace.api.update).toHaveBeenCalledWith(
      expect.objectContaining({ archived: !archived, revision: 3 }),
    )
  },
)

it.each(['operator', 'viewer'] as const)(
  'guards owner controls for a %s and opens discovery only for writers',
  async (access) => {
    const user = userEvent.setup()
    const workspace = fixture({ access })
    render(
      <WorkspaceContext.Provider value={workspace}>
        <SettingsPage />
      </WorkspaceContext.Provider>,
    )
    expect(screen.queryByRole('button', { name: 'Edit details' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Archive Target' })).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Open discovery' }))
    if (access === 'viewer') expect(workspace.navigate).not.toHaveBeenCalled()
    else expect(workspace.navigate).toHaveBeenCalledWith('chat', 'lead', '~discover')
  },
)
