// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { sample, workspace } from '../features/execution/tests/sample'
import { WorkspaceContext } from '../workspace'
import { Frame } from './navigation'
import { Appearance } from './appearance'
import type { Session } from './session'

function mount(canWrite = true) {
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
  const state = workspace(sample(), { canWrite })
  const session = {
    me: { name: 'Alex' },
    api: { targets: vi.fn().mockResolvedValue([state.target]) },
  } as unknown as Session
  render(
    <Appearance>
      <WorkspaceContext.Provider value={state}>
        <Frame session={session} error="">
          <h1>Test page</h1>
        </Frame>
      </WorkspaceContext.Provider>
    </Appearance>,
  )
  return state
}
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

it('finds a case by keyboard without an external search service', async () => {
  const user = userEvent.setup()
  const state = mount()
  await user.keyboard('{Control>}k{/Control}')
  const input = screen.getByRole('combobox')
  await user.type(input, state.snapshot.definition.cases[0].name)
  await user.keyboard('{Enter}')
  expect(location.hash).toBe('#/targets/project/cases/request')
})

it('leaves navigation available to viewers but disables launch', async () => {
  const state = mount(false)
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Start run' }))
  expect(state.launch).not.toHaveBeenCalled()
  expect(screen.getByRole('link', { name: 'Action matrix' })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: /Switch Target/ }))
  expect(await screen.findByRole('option', { name: /Fixture/ })).toBeTruthy()
})
