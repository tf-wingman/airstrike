// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { fixture } from './fixture'
import { RevisionInspector } from './RevisionInspector'

const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))

afterEach(cleanup)

function mount(number: number) {
  const workspace = fixture()
  const current = workspace.snapshot.definition
  const earlier = { ...current, agents: [] }
  const previous = { ...current, agents: [{ ...current.agents[0], name: 'Original' }] }
  workspace.api.revision = vi.fn(async (id) => (id === 1 ? earlier : id === 2 ? previous : current))
  const records = [3, 2, 1].map((revision) => ({
    revision,
    reason: 'Reason',
    actor: 'actor',
    created_at: '2026-02-13T02:04:00Z',
    digest: 'digest',
  }))
  const display = (context: typeof workspace) => (
    <WorkspaceContext.Provider value={context}>
      <RevisionInspector number={number} records={records} />
    </WorkspaceContext.Provider>
  )
  const { rerender } = render(display(workspace))
  return { workspace, previous, update: (next: typeof workspace) => rerender(display(next)) }
}

it('compares arbitrary revisions while always reviewing against the current definition before restore', async () => {
  const user = userEvent.setup()
  const { workspace, previous } = mount(2)
  expect(await screen.findByText('Changed')).toBeTruthy()
  await user.selectOptions(screen.getByRole('combobox'), '1')
  expect(await screen.findByText('Added')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Review restore' }))
  expect(screen.getByText('Changed')).toBeTruthy()
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(workspace.saveDefinition).toHaveBeenCalledWith(
    previous,
    'Restore definition from revision 2',
    3,
  )
  expect(workspace.navigate).toHaveBeenCalledWith('settings', 'revisions')
})

it('uses the preceding revision as the initial comparison for the current one', async () => {
  const user = userEvent.setup()
  const { workspace } = mount(3)
  expect(await screen.findByText('Changed')).toBeTruthy()
  expect((screen.getByRole('combobox') as HTMLSelectElement).value).toBe('2')
  await user.click(screen.getByRole('button', { name: 'Review restore' }))
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  expect(screen.queryByRole('button', { name: 'Save revision' })).toBeNull()
})

it('references the displayed historical revision without copying or restoring the definition', async () => {
  const { workspace } = mount(2)
  await userEvent.click(await screen.findByRole('button', { name: 'Ask in chat' }))
  expect(pick).toHaveBeenCalledExactlyOnceWith({
    target_id: workspace.target.id,
    revision: 3,
    page: 'settings',
    kind: 'revision',
    key: '2',
    config: {},
    column: '',
    dirty: false,
  })
  expect(workspace.navigate).toHaveBeenCalledExactlyOnceWith('settings', 'revisions')
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it('keeps the restore review pinned when a new working revision arrives', async () => {
  const user = userEvent.setup()
  const { workspace, update } = mount(2)
  await user.click(await screen.findByRole('button', { name: 'Review restore' }))
  update({ ...workspace, target: { ...workspace.target, revision: 4 } })
  expect(screen.getByText(/The Target changed/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it('rejects invalid revision links without querying the server', () => {
  const { workspace } = mount(NaN)
  expect(workspace.api.revision).not.toHaveBeenCalled()
  expect(screen.getByRole('alert').textContent).toContain('Select a revision')
})
