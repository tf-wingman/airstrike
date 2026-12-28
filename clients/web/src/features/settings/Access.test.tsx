// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { Member, Target } from '../../generated'
import { WorkspaceContext } from '../../workspace'
import { SettingsPage } from './index'
import { fixture } from './fixture'

const colleague: Member = {
  id: '0194403d-3000-729d-8bc8-9439471107a0',
  name: 'Reviewer',
  access: 'viewer',
}

function mount(overrides: Partial<Target> = {}) {
  const workspace = fixture(overrides)
  workspace.route.id = 'access'
  const members: Member[] = [{ ...workspace.me, access: 'owner' }, colleague]
  workspace.api.members = vi.fn().mockResolvedValue(members)
  workspace.api.changeMembership = vi.fn().mockResolvedValue(members)
  render(
    <WorkspaceContext.Provider value={workspace}>
      <SettingsPage />
    </WorkspaceContext.Provider>,
  )
  return workspace
}

afterEach(cleanup)

it('shows the principal ID to readers without fetching the membership list', () => {
  const { api, me } = mount({ access: 'viewer' })
  expect(screen.getByText(me.id)).toBeTruthy()
  expect(api.members).not.toHaveBeenCalled()
  expect(screen.queryByRole('button', { name: 'Add member' })).toBeNull()
})

it('requires a new principal UUID and an explicit access selection before adding a member', async () => {
  const user = userEvent.setup()
  const { api } = mount()
  await screen.findByRole('table')
  await user.click(screen.getByRole('button', { name: 'Add member' }))
  const dialog = within(screen.getByRole('dialog'))
  const input = dialog.getByLabelText('Principal ID')
  await user.type(input, colleague.id)
  await user.click(dialog.getByRole('button', { name: 'Add member' }))
  expect(api.changeMembership).not.toHaveBeenCalled()
  await user.clear(input)
  const id = '0194403d-3000-729d-8bc8-9439471107a1'
  await user.type(input, id)
  await user.selectOptions(dialog.getByRole('combobox'), 'operator')
  await user.click(dialog.getByRole('button', { name: 'Add member' }))
  expect(api.changeMembership).toHaveBeenCalledWith(id, { access: 'operator' })
})

it('blocks last-owner removal and requires an explicit removal action for other members', async () => {
  const user = userEvent.setup()
  const { api } = mount()
  await user.click(await screen.findByRole('button', { name: 'Edit access for Tester' }))
  await user.selectOptions(screen.getByRole('combobox'), 'remove')
  await user.click(screen.getByRole('button', { name: 'Remove access' }))
  expect(api.changeMembership).not.toHaveBeenCalled()
  expect(screen.getByText('Add another owner first.')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Cancel' }))
  await user.click(screen.getByRole('button', { name: 'Edit access for Reviewer' }))
  await user.selectOptions(screen.getByRole('combobox'), 'remove')
  expect(api.changeMembership).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Remove access' }))
  expect(api.changeMembership).toHaveBeenCalledWith(colleague.id, { access: null })
})

it('shows archived memberships as read only', async () => {
  const user = userEvent.setup()
  mount({ archived: true })
  await user.click(await screen.findByRole('button', { name: 'Edit access for Reviewer' }))
  expect(screen.queryByRole('dialog')).toBeNull()
})
