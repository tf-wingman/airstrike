// @vitest-environment jsdom
import { cleanup, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { AgentsPage } from './AgentsPage'
import { newAgent } from './definitions'

const author = {
  key: 'case_author',
  name: 'Case Author',
  kind: 'agent',
  ownership: 'agent',
  caller: 'Coordinator',
  description: 'Write reusable cases.',
  digest: 'digest',
  content: 'Write a case.',
} as const
const judge = { ...author, key: 'judge', name: 'Judge', caller: 'Results Coordinator' } as const
const agents = [
  { ...newAgent(author, []), name: 'Regression' },
  { ...newAgent(author, []), key: 'author-2', name: 'Explorer', disabled: true },
  newAgent(judge, []),
]
const api = {
  models: vi
    .fn()
    .mockResolvedValue([
      { provider: 'codex', available: true, models: [{ id: agents[0].model, efforts: ['high'] }] },
    ]),
  messages: vi
    .fn()
    .mockResolvedValue([{ target_id: 'other', agent: agents[0].key, content: 'unrelated' }]),
}
const saveDefinition = vi.fn()
const notice = vi.fn()
const navigate = vi.fn()
let route: { id?: string; sub?: string }
let stale = false
vi.mock('../../workspace', () => ({
  useWorkspace: () => ({
    api,
    navigate,
    saveDefinition,
    notice,
    route,
    canWrite: !stale,
    stale,
    target: { id: 'target' },
    me: { id: 'me' },
    eventTick: 0,
    revision: 4,
    snapshot: { definition: { agents, cases: [], behaviors: [] } },
    catalog: {
      roles: [
        author,
        judge,
        { ...author, key: 'case_runner', kind: 'core', ownership: 'core', name: 'Case Runner' },
      ],
    },
  }),
}))
afterEach(cleanup)
beforeEach(() => {
  route = {}
  stale = false
  vi.clearAllMocks()
})

it('groups instances by role and only offers supported conversations', async () => {
  const user = userEvent.setup()
  render(<AgentsPage />)
  const table = within(screen.getByRole('table'))
  await table.findAllByText('Available')
  expect(table.getAllByRole('button', { name: 'Chat' })).toHaveLength(2)
  await user.click(table.getByRole('button', { name: /Case Author/ }))
  expect(table.getByText(author.description)).toBeTruthy()
  await user.click(table.getByRole('button', { name: 'Add Agent' }))
  expect(screen.getByDisplayValue('case_author-2')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Cancel' }))
  await user.selectOptions(screen.getByLabelText('Filter Agents'), 'suspended')
  expect(table.getByText('Explorer')).toBeTruthy()
  expect(table.queryByText('Regression')).toBeNull()
})

it('keeps messages from another Target out of the inspector', async () => {
  const user = userEvent.setup()
  route = { id: 'case_author' }
  render(<AgentsPage />)
  const dialog = within(screen.getByRole('dialog'))
  await dialog.findByText('Available')
  expect(dialog.queryByText('unrelated')).toBeNull()
  await user.click(dialog.getByRole('button', { name: 'Open chat' }))
  expect(navigate).toHaveBeenCalledWith('chat', 'case_author')
})

it('links deterministic roles in the Program Tree to their contracts', async () => {
  const user = userEvent.setup()
  render(<AgentsPage />)
  await user.click(screen.getByRole('button', { name: 'Program Tree' }))
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Case Runner' }))
  expect(navigate).toHaveBeenCalledWith('programs', 'case_runner')
})

it('removes only the chosen instance after reviewing historical thread reuse', async () => {
  const user = userEvent.setup()
  route = { id: 'case_author' }
  render(<AgentsPage />)
  await user.click(screen.getByRole('button', { name: 'Remove Agent' }))
  expect(screen.getByText(/Reusing this key/)).toBeTruthy()
  expect(saveDefinition).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Confirm removal' }))
  expect(saveDefinition).toHaveBeenCalledWith(
    { cases: [], behaviors: [], agents: agents.slice(1) },
    expect.stringContaining('case_author'),
    4,
  )
  expect(navigate).toHaveBeenCalledWith('agents')
  expect(notice).toHaveBeenCalledWith('Removed Agent case_author.')
})

it('avoids assigning existing thread keys to a new Agent', async () => {
  const user = userEvent.setup()
  api.messages.mockResolvedValueOnce([{ target_id: 'target', agent: 'case_author-2' }])
  render(<AgentsPage />)
  await screen.findAllByText('Available')
  await user.click(screen.getByRole('button', { name: 'New Agent' }))
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: /Case Author/ }))
  expect(screen.getByDisplayValue('case_author-3')).toBeTruthy()
  await user.clear(screen.getByLabelText('Key'))
  await user.type(screen.getByLabelText('Key'), 'case_author-2')
  expect(screen.getByText(/resume an existing provider thread/)).toBeTruthy()
})

it('retains stale model details offline and rediscovers capabilities after reconnect', async () => {
  const { rerender } = render(<AgentsPage />)
  await screen.findAllByText('Available')
  stale = true
  rerender(<AgentsPage />)
  expect(screen.getByText(/Model availability is unverified/)).toBeTruthy()
  expect(screen.getAllByText('gpt-6.1-sol').length).toBeGreaterThan(0)
  expect(screen.getByRole('button', { name: 'New Agent' }).hasAttribute('disabled')).toBe(true)
  stale = false
  rerender(<AgentsPage />)
  await waitFor(() => expect(api.models).toHaveBeenCalledTimes(2))
  expect(await screen.findAllByText('Available')).toBeTruthy()
})

it('leaves an archived conversation inspectable without reviving a removed thread', async () => {
  const user = userEvent.setup()
  api.messages.mockResolvedValueOnce([
    {
      id: '1',
      target_id: 'target',
      agent: 'old',
      role: 'user',
      actor: 'me',
      content: '/approve case first @1',
      status: 'completed',
    },
    {
      id: '2',
      target_id: 'target',
      agent: 'old',
      role: 'assistant',
      actor: 'me',
      content: 'Approved first.',
      reply_to: '1',
      status: 'completed',
    },
  ])
  const { rerender } = render(<AgentsPage />)
  await user.click(await screen.findByText(/Archived conversations/))
  await user.click(screen.getByText('old'))
  expect(navigate).toHaveBeenCalledWith('agents', '~archive', 'old')
  route = { id: '~archive', sub: 'old' }
  rerender(<AgentsPage />)
  const dialog = within(screen.getByRole('dialog'))
  expect(dialog.getByText('Deterministic approval')).toBeTruthy()
  expect(dialog.getByText('Approved first.')).toBeTruthy()
  expect(dialog.queryByRole('button', { name: 'Send' })).toBeNull()
  expect(saveDefinition).not.toHaveBeenCalled()
})
