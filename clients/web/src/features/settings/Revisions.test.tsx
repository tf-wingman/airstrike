// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { SettingsPage } from './index'
import { fixture } from './fixture'

afterEach(cleanup)

function mount(sub?: string) {
  const workspace = fixture({ access: 'viewer' })
  workspace.route = { ...workspace.route, id: 'revisions', sub }
  workspace.api.revisions = vi.fn().mockResolvedValue(
    [1, 2, 3].map((revision) => ({
      revision,
      actor: 'Member',
      reason: revision === 2 ? 'Added cases' : 'Initial',
      created_at: '2026-03-14T12:00:00Z',
      digest: 'abc',
    })),
  )
  workspace.api.revision = vi
    .fn()
    .mockResolvedValue({ ...workspace.snapshot.definition, agents: [] })
  const view = (state: typeof workspace) => (
    <WorkspaceContext.Provider value={state}>
      <SettingsPage />
    </WorkspaceContext.Provider>
  )
  const { rerender } = render(view(workspace))
  return { workspace, update: (next: typeof workspace) => rerender(view(next)) }
}

it('filters revisions and links to an inspectable record without fetching every historical definition', async () => {
  const user = userEvent.setup()
  const { workspace } = mount()
  expect(
    (await screen.findAllByRole('link', { name: /Revision \d/ })).map((link) => link.textContent),
  ).toEqual(['Revision 3', 'Revision 2', 'Revision 1'])
  await user.type(screen.getByRole('searchbox'), 'cases')
  const link = screen.getByRole('link', { name: /Revision \d/ })
  expect(link.getAttribute('href')).toBe(
    '#/targets/' + workspace.target.id + '/settings/revisions/2',
  )
  expect(workspace.api.revision).not.toHaveBeenCalled()
})

it('opens a revision link in read-only mode for viewers', async () => {
  const user = userEvent.setup()
  const { workspace } = mount('2')
  expect(await screen.findByText('Removed')).toBeTruthy()
  expect(workspace.api.revision).toHaveBeenCalledWith(2, expect.any(AbortSignal))
  await user.click(screen.getByRole('button', { name: 'Review restore' }))
  expect(screen.queryByRole('button', { name: 'Save revision' })).toBeNull()
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it('aborts and clears stale inspections when the selected revision changes', async () => {
  const { workspace, update } = mount('2')
  expect(await screen.findByText('Removed')).toBeTruthy()
  const signal = vi.mocked(workspace.api.revision).mock.calls[0][1]
  update({ ...workspace, route: { ...workspace.route, sub: 'bad' } })
  expect(signal?.aborted).toBe(true)
  expect(screen.queryByText('Removed')).toBeNull()
  expect(workspace.api.revision).toHaveBeenCalledOnce()
})
