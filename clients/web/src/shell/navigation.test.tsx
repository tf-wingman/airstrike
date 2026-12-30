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

it('groups test design, execution and automation and keeps Hosts searchable', async () => {
  const user = userEvent.setup()
  mount()
  const nav = screen.getByRole('navigation', { name: 'Target workspaces' })
  expect([...nav.querySelectorAll('h2')].map((h) => h.textContent)).toEqual([
    'Test Design',
    'Test Execution',
    'Automation',
  ])
  expect([...nav.querySelectorAll('a')].map((link) => link.textContent)).toEqual([
    'Overview',
    'Resources',
    'Spec Matrices',
    'Test Cases',
    'Campaigns',
    'Runs',
    'Results',
    'Incidents',
    'Agents',
    'Programs',
    'Settings',
  ])
  await user.keyboard('{Control>}k{/Control}')
  await user.type(screen.getByRole('combobox'), 'hosts')
  await user.keyboard('{Enter}')
  expect(location.hash).toBe('#/targets/project/hosts')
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

it('opens an older run by complete ID without loading intervening pages', async () => {
  const user = userEvent.setup()
  const state = mount()
  state.hasOlderRuns = true
  state.loadOlderRuns = vi.fn()
  const id = '0194403d-3000-729d-8bc8-943947110798'
  await user.keyboard('{Control>}k{/Control}')
  const input = screen.getByRole('combobox')
  await user.type(input, 'earlier-item')
  expect(screen.getByText('No matches in loaded items')).toBeTruthy()
  await user.clear(input)
  await user.type(input, id)
  await user.keyboard('{Enter}')
  expect(location.hash).toBe('#/targets/project/runs/' + id)
  expect(state.loadOlderRuns).not.toHaveBeenCalled()
})

it('opens a named specification directly from Quick find', async () => {
  const user = userEvent.setup()
  const state = mount()
  state.snapshot.definition.matrices = [
    {
      name: 'Edit access',
      key: 'editor-access',
      description: '',
      dimensions: [],
      values: {},
      columns: ['action:edit'],
      variants: [],
    },
  ]
  await user.keyboard('{Control>}k{/Control}')
  await user.type(screen.getByRole('combobox'), 'editor-access')
  expect(screen.getByRole('option', { name: 'Edit access, Spec Matrices' })).toBeTruthy()
  await user.keyboard('{Enter}')
  expect(decodeURIComponent(location.hash)).toBe(
    '#/targets/project/matrix//{"matrix":"editor-access"}',
  )
})

it('opens the working matrix by behavior key even if the display name differs', async () => {
  const user = userEvent.setup()
  const state = mount()
  const behavior = state.snapshot.definition.behaviors[0]
  behavior.key = 'receipt-2026'
  await user.keyboard('{Control>}k{/Control}')
  await user.type(screen.getByRole('combobox'), behavior.key)
  expect(screen.getByRole('option', { name: /Acknowledge request/ })).toBeTruthy()
  await user.keyboard('{Enter}')
  expect(location.hash).toBe('#/targets/project/matrix//receipt-2026')
})

it('keeps imported key-only cases and complete run IDs searchable', async () => {
  const user = userEvent.setup()
  const state = mount()
  state.snapshot.definition.cases[0].name = ''
  await user.keyboard('{Control>}k{/Control}')
  const search = screen.getByRole('combobox')
  await user.type(search, 'request')
  expect(screen.getByRole('option', { name: 'request, Test Cases' })).toBeTruthy()
  await user.clear(search)
  await user.type(search, 'first-run')
  await user.keyboard('{Enter}')
  expect(location.hash).toBe('#/targets/project/runs/first-run')
})

it('leaves navigation available to viewers but disables launch', async () => {
  const state = mount(false)
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Start run' }))
  expect(state.launch).not.toHaveBeenCalled()
  expect(screen.getByRole('link', { name: 'Spec Matrices' })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: /Switch Target/ }))
  expect(await screen.findByRole('option', { name: /Fixture/ })).toBeTruthy()
})
