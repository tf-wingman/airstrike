// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { ChatView, Message } from '../../generated'
import type { TargetRoute } from '../../routes'
import { ChatPage as Conversation } from './ChatPage'
import { ChatDockContext, useChatDock } from '../../shell/chatDock'

function ChatPage({ open = true }: { open?: boolean }) {
  const dock = useChatDock()
  return (
    <ChatDockContext.Provider
      value={{
        ...dock,
        open,
        selected,
        clear,
        request: { agent: route.id, seed: route.sub, focus: 0 },
      }}
    >
      <Conversation />
    </ChatDockContext.Provider>
  )
}

const agent = {
  key: 'coordinator',
  name: 'Coordinator',
  role: 'coordinator',
  model: 'example',
  provider: 'codex',
  effort: 'high',
  instructions: 'Coordinate the Target.',
  disabled: false,
}
const turn: Message = {
  id: '1',
  agent: agent.key,
  target_id: 'a',
  actor: 'me',
  role: 'user',
  content: 'hello',
  status: 'queued',
  updated_at: '2026-01-01T00:00:00Z',
  created_at: '2026-01-01T00:00:00Z',
  model: 'example',
  effort: 'high',
  reply_to: null,
  error: '',
}
const api = {
  messages: vi.fn(),
  models: vi.fn(),
  sendMessage: vi.fn(),
  interrupt: vi.fn(),
}
const inferred = { key: 'draft', name: 'Draft', origin: 'inferred' }
let targetId: string
let writes: boolean
let isOwner: boolean
let compressed = false
let tick: number
let route: { id?: string; sub?: string }
let workspace: TargetRoute
let selected: ChatView | undefined
const clear = vi.fn()
const overview = {
  target_id: 'a',
  page: 'overview',
  revision: 1,
  kind: '',
  key: '',
  column: '',
  config: {},
  dirty: false,
}
const cell: ChatView = {
  ...overview,
  page: 'matrix',
  kind: 'cell',
  key: 'editing',
  config: { role: 'editor' },
  column: 'action:reopen',
  from: 'off',
}
let context: string
const clearChatContext = vi.fn()
const navigate = vi.fn()
const saveDefinition = vi.fn()
const notice = vi.fn()
vi.mock('../../workspace', () => ({
  useWorkspace: () => ({
    api,
    target: { id: targetId },
    me: { id: 'me' },
    eventTick: tick,
    canWrite: writes,
    isOwner,
    route: workspace,
    navigate,
    saveDefinition,
    notice,
    catalog: {
      roles: [
        {
          key: agent.role,
          name: agent.name,
          ownership: 'agent',
          kind: 'agent',
          content: agent.instructions,
        },
      ],
    },
    chatContext: context,
    clearChatContext,
    revision: tick,
    snapshot: {
      target: { id: targetId, revision: tick },
      definition: {
        actions: [],
        cases: [],
        behaviors: [{ key: 'save', name: 'Save a note' }],
        hosts: [
          { ...inferred, binding: '' },
          { ...inferred, key: 'bound', binding: 'local' },
          { ...inferred, key: 'known', origin: 'approved', binding: 'local' },
        ],
        resources: [
          { ...inferred, disabled: true },
          { ...inferred, key: 'enabled', disabled: false },
        ],
        dimensions: [inferred, { key: 'legacy', name: 'Legacy' }],
        matrices: [
          {
            ...inferred,
            key: 'editing',
            name: 'Editing',
            dimensions: ['role'],
            columns: ['action:save', 'action:reopen'],
            product: compressed
              ? {
                  default: 'required',
                  overrides: [
                    { config: { role: 'viewer' }, cells: { 'action:save': { intent: 'off' } } },
                  ],
                }
              : undefined,
            variants: compressed
              ? []
              : [
                  {
                    config: { role: 'editor' },
                    cells: { 'action:save': 'required', 'action:reopen': 'off' },
                  },
                  { config: { role: 'viewer' }, cells: { 'action:save': 'not_applicable' } },
                ],
          },
          { ...inferred, key: 'manual', origin: 'manual' },
        ],
        campaigns: [
          { ...inferred, retired: false },
          { ...inferred, key: 'retired', retired: true },
        ],
        programs: [
          { ...inferred, active: false },
          { ...inferred, key: 'active', active: true },
          { ...inferred, key: 'human', origin: 'manual', active: false },
        ],
        agents: [agent, { ...agent, key: 'analyst', name: 'Analyst', role: 'analyst' }],
      },
    },
  }),
}))
beforeEach(() => {
  compressed = false
  vi.resetAllMocks()
  targetId = 'a'
  writes = true
  isOwner = false
  tick = 1
  workspace = { targetId, page: 'overview' }
  selected = undefined
  route = {}
  context = ''
  api.messages.mockResolvedValue([])
  api.models.mockResolvedValue([
    { provider: 'codex', available: true, models: [{ id: 'example', efforts: ['high'] }] },
  ])
  api.sendMessage.mockResolvedValue(turn)
})
afterEach(cleanup)

function typeRequest(content: string) {
  fireEvent.change(screen.getByLabelText('Message'), { target: { value: content } })
}

it('keeps a draft but pauses history reads while the panel is collapsed', async () => {
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('Unsaved question')
  rerender(<ChatPage open={false} />)
  tick++
  rerender(<ChatPage open={false} />)
  expect(api.messages).toHaveBeenCalledOnce()
  api.messages.mockResolvedValue([{ ...turn, status: 'completed', content: 'While away' }])
  rerender(<ChatPage />)
  await screen.findByText('While away')
  expect(api.messages).toHaveBeenCalledTimes(2)
  expect(screen.getByDisplayValue('Unsaved question')).toBeTruthy()
})

it('shows the exact selected cell and attaches only saved identifiers to a question', async () => {
  const user = userEvent.setup()
  workspace = { targetId, page: 'matrix', sub: JSON.stringify({ matrix: 'editing' }) }
  selected = cell
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  const focus = screen.getByRole('group', { name: 'Chat context' })
  expect(focus.textContent).toContain('Editing · reopen · Off')
  expect(focus.textContent).toContain('role=editor')
  typeRequest('Explain this cell')
  await user.click(screen.getByRole('button', { name: 'Send' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: 'Explain this cell', view: cell },
    expect.any(AbortSignal),
  )
})

it('drops the selection when switching matrices, and can exclude the page', async () => {
  const user = userEvent.setup()
  workspace = { targetId, page: 'matrix', sub: JSON.stringify({ matrix: 'editing' }) }
  selected = cell
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('/edit Change the suite')
  expect(screen.getByRole('button', { name: 'Send /edit' }).hasAttribute('disabled')).toBe(true)
  workspace = { ...workspace, sub: JSON.stringify({ matrix: 'manual' }) }
  rerender(<ChatPage />)
  expect(clear).toHaveBeenCalled()
  expect(screen.getByRole('group', { name: 'Chat context' }).textContent).not.toContain('Editing')
  await user.click(screen.getByRole('button', { name: 'Exclude current view' }))
  await user.click(screen.getByRole('button', { name: 'Send /edit' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: '/edit Change the suite' },
    expect.any(AbortSignal),
  )
})

it('previews one exact control and requires the named button even with the model offline', async () => {
  const user = userEvent.setup()
  api.models.mockResolvedValue([])
  isOwner = true
  workspace = { targetId, page: 'matrix', sub: JSON.stringify({ matrix: 'editing' }) }
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  const content = 'Turn on this button in this matrix'
  typeRequest(content)
  expect(screen.getByRole('button', { name: 'Apply' }).hasAttribute('disabled')).toBe(true)
  expect(screen.getByText(/Select the matching control/)).toBeTruthy()
  selected = cell
  rerender(<ChatPage />)
  expect(screen.getByText(/Tick 1 cell. No run starts./)).toBeTruthy()
  const button = screen.getByRole('button', { name: 'Tick' })
  fireEvent.keyDown(screen.getByLabelText('Message'), { key: 'Enter', ctrlKey: true })
  expect(document.activeElement).toBe(button)
  expect(api.sendMessage).not.toHaveBeenCalled()
  await user.click(button)
  expect(api.sendMessage).toHaveBeenCalledExactlyOnceWith(
    { agent: agent.key, content, view: cell, action: 'enable' },
    expect.any(AbortSignal),
  )
  expect(saveDefinition).not.toHaveBeenCalled()
})

it('a direct control can be quoted as a question and never repeats on history load', async () => {
  isOwner = true
  selected = cell
  workspace = { targetId, page: 'matrix', sub: JSON.stringify({ matrix: 'editing' }) }
  const content = 'turn this on'
  const receipt = {
    ...turn,
    model: '',
    status: 'completed',
    content: content + '\n\nAirStrike context (reference only)\nmatrix',
  }
  api.messages.mockResolvedValue([
    receipt,
    { ...receipt, id: '2', reply_to: receipt.id, role: 'assistant', content: 'Ticked.' },
  ])
  const user = userEvent.setup()
  render(<ChatPage />)
  expect(await screen.findByText('Direct control')).toBeTruthy()
  expect(screen.getByText('AirStrike')).toBeTruthy()
  typeRequest(content)
  await user.selectOptions(screen.getByLabelText('Request mode'), 'Ask')
  expect(screen.getByText('Read-only conversation')).toBeTruthy()
  expect(api.sendMessage).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Send' }))
  expect(api.sendMessage).toHaveBeenCalledExactlyOnceWith(
    { agent: agent.key, content: '“turn this on”', view: cell },
    expect.any(AbortSignal),
  )
})

it('shows discovery effects and keeps a draft until the user explicitly sends', async () => {
  const user = userEvent.setup()
  route = { id: 'coordinator', sub: '~discover' }
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  expect(screen.getByText(/add inferred testing details/)).toBeTruthy()
  expect(api.sendMessage).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Send /discover' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: 'coordinator', content: expect.stringMatching(/^\/discover /), view: overview },
    expect.any(AbortSignal),
  )
  expect(await screen.findByText('Turn queued')).toBeTruthy()
  expect(api.sendMessage).toHaveBeenCalledOnce()
})

it('stages an iteration with an explicit goal and leaves job controls separate from interrupt', async () => {
  const user = userEvent.setup()
  render(<ChatPage />)
  await user.click(await screen.findByRole('button', { name: /^\/iterate / }))
  const draft = (screen.getByLabelText('Message') as HTMLTextAreaElement).value
  expect(draft).toMatch(/^\/iterate Test one repeat-safe workflow/)
  expect(screen.getByText(/Use repeat-safe fixtures only/).textContent).toContain(
    'repeat the same steps once',
  )
  expect(api.sendMessage).not.toHaveBeenCalled()
  api.sendMessage.mockResolvedValueOnce({ ...turn, content: draft })
  await user.click(screen.getByRole('button', { name: 'Send /iterate' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: draft, view: overview },
    expect.any(AbortSignal),
  )
  expect(await screen.findByText('Iteration queued')).toBeTruthy()
  expect(screen.getByText(/Manage accepted jobs separately/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Runs' }))
  expect(navigate).toHaveBeenCalledWith('runs')
  expect(api.interrupt).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Interrupt' }))
  expect(api.interrupt).toHaveBeenCalledWith(agent.key, expect.any(AbortSignal))
  expect(api.sendMessage).toHaveBeenCalledOnce()
})

it('allows a bare /iterate only after Send and keeps /run a single launch with a required goal', async () => {
  const user = userEvent.setup()
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  const select = screen.getByLabelText('Request mode')
  await user.selectOptions(select, '/run')
  expect(screen.getByText(/start one run/)).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Send /run' }).hasAttribute('disabled')).toBe(true)
  await user.selectOptions(select, '/iterate')
  expect(api.sendMessage).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Send /iterate' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: '/iterate', view: overview },
    expect.any(AbortSignal),
  )
})

it('keeps a quoted run command read-only when switching to Ask', async () => {
  const user = userEvent.setup()
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('/review /run smoke')
  await user.selectOptions(screen.getByLabelText('Request mode'), 'Ask')
  expect(screen.getByText('Read-only conversation')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Send' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: '“/run smoke”', view: overview },
    expect.any(AbortSignal),
  )
})

it('attaches explicit context as data, leaves history alone on open and deduplicates acknowledgments', async () => {
  const user = userEvent.setup()
  context = '/run sample'
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  expect(api.sendMessage).not.toHaveBeenCalled()
  typeRequest('hello')
  await user.click(screen.getByRole('button', { name: 'Send' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    {
      agent: agent.key,
      content: 'hello\n\nAirStrike context (reference only)\n/run sample',
      view: overview,
    },
    expect.any(AbortSignal),
  )
  expect(clearChatContext).toHaveBeenCalledOnce()
  api.messages.mockResolvedValue([
    { ...turn, status: 'completed' },
    { ...turn, id: '2', content: '<img src=x>', role: 'assistant', status: 'completed' },
  ])
  tick++
  rerender(<ChatPage />)
  expect(await screen.findByText('<img src=x>')).toBeTruthy()
  expect(screen.getAllByText('hello')).toHaveLength(1)
  expect(screen.queryByRole('img')).toBeNull()
  expect(screen.queryByText('Turn queued')).toBeNull()
})

it('does not let an interrupted request or provider prompt assert that work stopped', async () => {
  const user = userEvent.setup()
  api.messages.mockResolvedValue([{ ...turn, status: 'running' }])
  const { rerender } = render(<ChatPage />)
  await user.click(await screen.findByRole('button', { name: 'Interrupt' }))
  expect(api.interrupt).toHaveBeenCalledWith(agent.key, expect.any(AbortSignal))
  expect(await screen.findByText(/Waiting for confirmation/)).toBeTruthy()
  api.messages.mockResolvedValue([{ ...turn, status: 'uncertain' }])
  tick++
  rerender(<ChatPage />)
  expect(await screen.findByText('Uncertain')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Interrupt' })).toBeNull()
})

it('drops the previous Target draft and ignores late responses after a switch', async () => {
  const user = userEvent.setup()
  let resolve!: (m: Message) => void
  api.sendMessage.mockReturnValue(
    new Promise<Message>((r) => {
      resolve = r
    }),
  )
  context = 'previous case'
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('private draft')
  await user.click(screen.getByRole('button', { name: 'Send' }))
  targetId = 'b'
  context = 'another case'
  api.messages.mockResolvedValue([
    { ...turn, target_id: 'b', content: 'new Target', status: 'completed' },
  ])
  rerender(<ChatPage />)
  await act(async () => resolve(turn))
  expect(await screen.findByText('new Target')).toBeTruthy()
  expect(screen.queryByDisplayValue('private draft')).toBeNull()
  expect(screen.queryByText('hello')).toBeNull()
  expect(clearChatContext).not.toHaveBeenCalled()
})

it('disables incompatible role commands and stale effort selections', async () => {
  route = { id: 'analyst' }
  api.models.mockResolvedValue([
    { provider: 'codex', available: true, models: [{ id: 'example', efforts: ['low'] }] },
  ])
  render(<ChatPage />)
  await screen.findByText('Ask Analyst')
  expect(screen.queryByRole('button', { name: /^\/iterate / })).toBeNull()
  typeRequest('/iterate')
  expect(screen.getByText(/cannot use \/iterate/)).toBeTruthy()
  typeRequest('/run tests')
  expect(screen.getByText(/cannot use \/run/)).toBeTruthy()
  await waitFor(() =>
    expect(screen.getByText(/does not support the requested effort/)).toBeTruthy(),
  )
  expect(screen.getByRole('button', { name: 'Send' }).hasAttribute('disabled')).toBe(true)
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('lets an operator correct the model in place without losing or sending a draft', async () => {
  const user = userEvent.setup()
  context = 'Current matrix'
  api.models.mockResolvedValue([
    { provider: 'codex', available: true, models: [{ id: 'other', efforts: ['high'] }] },
  ])
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('Compare the run with this requirement')
  await user.click(await screen.findByRole('button', { name: 'Edit Agent' }))
  await user.selectOptions(screen.getByLabelText('Model'), 'other')
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  expect(saveDefinition).toHaveBeenCalledWith(
    expect.objectContaining({
      agents: expect.arrayContaining([{ ...agent, model: 'other' }]),
    }),
    expect.stringContaining(agent.key),
    tick,
  )
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(screen.getByDisplayValue('Compare the run with this requirement')).toBeTruthy()
  expect(screen.getByText(context)).toBeTruthy()
  expect(navigate).not.toHaveBeenCalled()
  expect(clearChatContext).not.toHaveBeenCalled()
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('recovers from a disconnected provider on refresh with no automatic submission', async () => {
  const user = userEvent.setup()
  api.models.mockResolvedValueOnce([
    { provider: 'codex', available: false, models: [], message: 'No connection.' },
  ])
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('Stay here')
  await user.click(await screen.findByText('Server setup'))
  expect(screen.getByText('codex_binary')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Send' }).hasAttribute('disabled')).toBe(true)
  await user.click(screen.getByRole('button', { name: 'Refresh thread and models' }))
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Send' }).hasAttribute('disabled')).toBe(false),
  )
  expect(screen.getByDisplayValue('Stay here')).toBeTruthy()
  expect(screen.queryByText('Server setup')).toBeNull()
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('pins a single explicit approval to the reviewed revision without a model', async () => {
  const user = userEvent.setup()
  api.models.mockResolvedValue([])
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  await user.selectOptions(screen.getByLabelText('Request mode'), '/approve')
  await user.selectOptions(screen.getByLabelText('Detail to approve'), 'behavior save')
  expect(screen.getByText(/Review Save a note in Target revision 1/)).toBeTruthy()
  tick++
  rerender(<ChatPage />)
  expect(screen.getByRole('button', { name: 'Send /approve' }).hasAttribute('disabled')).toBe(true)
  await user.selectOptions(screen.getByLabelText('Detail to approve'), 'behavior save')
  await user.click(screen.getByRole('button', { name: 'Send /approve' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: 'coordinator', content: '/approve behavior save @2' },
    expect.any(AbortSignal),
  )
})

it.each(['expected_behavior', 'expected-behavior'])(
  'recognizes /approve %s and pins the same saved entry',
  async (alias) => {
    const user = userEvent.setup()
    render(<ChatPage />)
    await screen.findByText('Ask Coordinator')
    typeRequest('/approve ' + alias + ' save')
    expect(
      screen.getByRole('option', {
        name: 'Expected behavior · Save a note · save',
        selected: true,
      }),
    ).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'Send /approve' }))
    expect(api.sendMessage).toHaveBeenCalledWith(
      { agent: 'coordinator', content: '/approve behavior save @1' },
      expect.any(AbortSignal),
    )
  },
)

it('offers owners eligible drafts and idempotent endorsements without changing bindings', async () => {
  const user = userEvent.setup()
  isOwner = true
  api.models.mockResolvedValue([])
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  await user.selectOptions(screen.getByLabelText('Request mode'), '/approve')
  const details = screen.getByLabelText('Detail to approve') as HTMLSelectElement
  expect(Array.from(details.options, (item) => item.value)).toEqual([
    '',
    'behavior save',
    'host draft',
    'host known',
    'resource draft',
    'dimension draft',
    'matrix editing',
    'campaign draft',
    'program draft',
  ])
  expect(screen.getByText('Host · Draft · known · Approved')).toBeTruthy()
  expect(screen.getByText(/activates nothing/)).toBeTruthy()
  typeRequest('/approve program active')
  expect(screen.getByRole('button', { name: 'Send /approve' }).hasAttribute('disabled')).toBe(true)
  await user.selectOptions(details, 'program draft')
  expect(screen.getByText(/Review Draft in Target revision 1/)).toBeTruthy()
  expect(api.sendMessage).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Send /approve' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: '/approve program draft @1' },
    expect.any(AbortSignal),
  )
})

it('lets owners review the matrix and explicitly approve its pinned revision offline from the provider', async () => {
  const user = userEvent.setup()
  isOwner = true
  api.models.mockResolvedValue([])
  route = { id: agent.key, sub: '~approve-matrix~editing~1' }
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  expect(screen.getByDisplayValue('/approve matrix editing @1')).toBeTruthy()
  await user.click(screen.getByText('Review Editing in Target revision 1'))
  expect(
    screen.getByText(
      /2 configurations · 2 columns · 1 ticked · 1 unticked · 1 inapplicable · 1 undecided/,
    ),
  ).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Open Spec Matrix' }))
  expect(navigate).toHaveBeenCalledWith('matrix', undefined, JSON.stringify({ matrix: 'editing' }))
  expect(api.sendMessage).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Send /approve' }))
  expect(api.sendMessage).toHaveBeenCalledWith(
    { agent: agent.key, content: '/approve matrix editing @1' },
    expect.any(AbortSignal),
  )
})

it('reviews product defaults and exceptions without reporting an empty matrix', async () => {
  const user = userEvent.setup()
  isOwner = true
  compressed = true
  api.models.mockResolvedValue([])
  route = { id: agent.key, sub: '~approve-matrix~editing~1' }
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  await user.click(screen.getByText('Review Editing in Target revision 1'))
  expect(
    screen.getByText(
      /All supported combinations · 1 parameter · 2 columns · Default required · 0 column defaults · 1 configuration with overrides/,
    ),
  ).toBeTruthy()
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('blocks a matrix approval link and direct command for non-owners', async () => {
  route = { id: agent.key, sub: '~approve-matrix~editing~1' }
  render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  expect(screen.queryByDisplayValue('/approve matrix editing @1')).toBeNull()
  typeRequest('/approve matrix editing')
  expect(screen.getByRole('button', { name: 'Send /approve' }).hasAttribute('disabled')).toBe(true)
  expect(screen.queryByText(/Review Editing/)).toBeNull()
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('stages a Program approval from its inspector and requires review again on drift', async () => {
  isOwner = true
  route = { id: agent.key, sub: '~approve-program~draft~1' }
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  expect(screen.getByDisplayValue('/approve program draft @1')).toBeTruthy()
  expect(screen.getByText(/Review Draft in Target revision 1/)).toBeTruthy()
  expect(api.sendMessage).not.toHaveBeenCalled()
  tick++
  rerender(<ChatPage />)
  expect(screen.getByText(/Revision changed/)).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Send /approve' }).hasAttribute('disabled')).toBe(true)
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('blocks owner-only approval when authority changes before submission', async () => {
  const user = userEvent.setup()
  isOwner = true
  const { rerender } = render(<ChatPage />)
  await screen.findByText('Ask Coordinator')
  typeRequest('/approve dimension draft')
  expect(screen.getByRole('button', { name: 'Send /approve' }).hasAttribute('disabled')).toBe(false)
  isOwner = false
  rerender(<ChatPage />)
  expect(screen.getByText(/Other drafts require a Target owner/)).toBeTruthy()
  expect(screen.queryByText('Parameter · Draft · draft')).toBeNull()
  expect(screen.getByRole('button', { name: 'Send /approve' }).hasAttribute('disabled')).toBe(true)
  await user.click(screen.getByLabelText('Message'))
  await user.keyboard('{Control>}{Enter}{/Control}')
  expect(api.sendMessage).not.toHaveBeenCalled()
})

it('only offers interruption to the sender or an owner', async () => {
  const user = userEvent.setup()
  api.messages.mockResolvedValue([{ ...turn, actor: 'other' }])
  const { rerender } = render(<ChatPage />)
  const button = await screen.findByRole('button', { name: 'Interrupt' })
  expect(button.hasAttribute('disabled')).toBe(true)
  expect(screen.getByText(/Only the sender/)).toBeTruthy()
  await user.click(button)
  expect(api.interrupt).not.toHaveBeenCalled()
  isOwner = true
  rerender(<ChatPage />)
  await user.click(button)
  expect(api.interrupt).toHaveBeenCalledOnce()
})
