// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ProgramsPage } from './ProgramsPage'

const role = {
  key: 'report_renderer',
  name: 'Report Renderer',
  caller: 'Results Coordinator',
  ownership: 'default',
  kind: 'renderer',
  content: '{"title":"Default report"}',
  digest: '0123456789',
}
const program = {
  key: 'custom',
  parent: role.key,
  kind: role.kind,
  name: 'Custom report',
  content: '{"title":"My report"}',
  active: true,
}
const core = {
  ...role,
  key: 'test_executor',
  name: 'Test Executor',
  ownership: 'core',
  kind: 'core',
}
const saveDefinition = vi.fn()
const notice = vi.fn()
const navigate = vi.fn()
const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))
const agents = [{ role: 'coordinator', key: 'lead', disabled: false }]
const api = {
  revisions: vi.fn(async () => [{ revision: 1, reason: 'Earlier' }]),
  revision: vi.fn(async () => ({
    programs: [{ ...program, content: '{"title":"Prior report"}' }],
  })),
}
let route: { id?: string; sub?: string }
let canWrite: boolean
let origin: 'approved' | 'inferred' | undefined
let active: boolean
vi.mock('../../workspace', () => ({
  useWorkspace: () => ({
    target: { id: 'target' },
    catalog: { roles: [core, role, { ...role, ownership: 'agent', name: 'Judge' }] },
    snapshot: {
      definition: {
        programs: [origin ? { ...program, active, origin } : program],
        cases: [],
        agents,
      },
    },
    route,
    isOwner: true,
    navigate,
    canWrite,
    revision: 2,
    saveDefinition,
    notice,
    api,
  }),
}))
beforeEach(() => {
  route = {}
  canWrite = true
  origin = undefined
  active = true
  vi.clearAllMocks()
})
afterEach(cleanup)

it('keeps core read-only and excludes Agent roles from the deterministic catalog', async () => {
  const user = userEvent.setup()
  route = { id: core.key }
  render(<ProgramsPage />)
  const inspector = within(screen.getByRole('dialog'))
  expect(screen.getByRole('heading', { name: 'Programs', level: 1 })).toBeTruthy()
  expect(inspector.getByText('Locked')).toBeTruthy()
  expect(inspector.queryByRole('button', { name: /clone|edit/i })).toBeNull()
  expect(screen.queryByText('Judge')).toBeNull()
  await user.selectOptions(screen.getByLabelText('Program ownership'), 'Target')
  expect(screen.queryByRole('button', { name: 'Test Executor' })).toBeNull()
  expect(screen.getByRole('button', { name: program.name })).toBeTruthy()
  expect(within(screen.getByRole('table')).getByText('Manual')).toBeTruthy()
})

it.each(['inferred', 'approved'] as const)(
  'protects %s attribution during direct edits and explains promotion',
  async (tag) => {
    const user = userEvent.setup()
    origin = tag
    route = { id: role.key, sub: program.key }
    render(<ProgramsPage />)
    const label = tag === 'inferred' ? 'Inferred' : 'Approved'
    expect(within(screen.getByRole('table')).getByText(label)).toBeTruthy()
    const detail = within(screen.getByRole('dialog'))
    expect(detail.getByText(label)).toBeTruthy()
    expect(detail.getByRole('button', { name: role.key })).toBeTruthy()
    await user.click(detail.getByRole('button', { name: 'Edit Program' }))
    expect(screen.getByText(/makes it Manual/)).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'JSON' }))
    const editor = screen.getByLabelText('Report Renderer JSON')
    const edited = { ...program, name: 'Adjusted report', origin }
    fireEvent.change(editor, { target: { value: JSON.stringify({ ...edited, origin: 'manual' }) } })
    await user.click(screen.getByRole('button', { name: 'Review changes' }))
    expect(screen.getByRole('alert').textContent).toContain('origin unchanged')
    expect(saveDefinition).not.toHaveBeenCalled()
    fireEvent.change(editor, { target: { value: JSON.stringify(edited) } })
    await user.click(screen.getByRole('button', { name: 'Review changes' }))
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    expect(saveDefinition).toHaveBeenCalledWith(
      { cases: [], programs: [edited], agents },
      expect.stringContaining('Edit Program'),
      2,
    )
  },
)

it('opens a pinned Coordinator draft for an inactive inferred Program without editing it', async () => {
  const user = userEvent.setup()
  origin = 'inferred'
  active = false
  route = { id: role.key, sub: program.key }
  render(<ProgramsPage />)
  expect(screen.getByText('/approve program custom @2')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Review in Chat' }))
  expect(navigate).toHaveBeenCalledWith('programs')
  expect(navigate).toHaveBeenCalledWith('chat', 'lead', '~approve-program~custom~2')
  expect(pick).not.toHaveBeenCalled()
  expect(saveDefinition).not.toHaveBeenCalled()
})

it.each([
  { id: role.key, sub: program.key, kind: 'program', enabled: true },
  { id: role.key, sub: undefined, kind: 'program_role', enabled: undefined },
  { id: core.key, sub: undefined, kind: 'program_role', enabled: undefined },
])('pins $id / $sub to chat and keeps built-ins read-only', async ({ id, sub, kind, enabled }) => {
  route = { id, sub }
  render(<ProgramsPage />)
  await userEvent.click(screen.getByRole('button', { name: 'Ask in chat' }))
  expect(pick).toHaveBeenCalledWith(
    expect.objectContaining({
      target_id: 'target',
      revision: 2,
      page: 'programs',
      kind,
      key: sub ?? id,
      enabled,
    }),
  )
  expect(navigate).toHaveBeenCalledExactlyOnceWith('programs')
  expect(saveDefinition).not.toHaveBeenCalled()
})

it('requires explicit activation of a copy and warns about the replaced renderer', async () => {
  const user = userEvent.setup()
  origin = 'approved'
  render(<ProgramsPage />)
  await user.click(screen.getByRole('button', { name: 'Clone' }))
  const activate = screen.getByRole('checkbox', {
    name: 'Activate for future plans',
  }) as HTMLInputElement
  expect(activate.checked).toBe(false)
  expect(screen.getByText(/starts as Manual/)).toBeTruthy()
  await user.click(activate)
  expect(screen.getByText(/replace Custom report/)).toBeTruthy()
  expect(screen.getByText(/also makes Custom report Manual/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  expect(saveDefinition).toHaveBeenCalledWith(
    {
      cases: [],
      agents,
      programs: [
        { ...program, origin: 'approved', active: false },
        expect.objectContaining({ parent: role.key, content: role.content, active: true }),
      ],
    },
    expect.stringContaining('Clone'),
    2,
  )
  expect(program.active).toBe(true)
  expect(notice).toHaveBeenCalledWith(expect.stringMatching(/saved and active for future plans/))
})

it('loads a selected previous revision and restores it through a new reviewed edit', async () => {
  const user = userEvent.setup()
  route = { id: role.key, sub: program.key }
  render(<ProgramsPage />)
  await screen.findByRole('option', { name: /Earlier/ })
  await user.selectOptions(screen.getByLabelText(/Compare with Target revision/), '1')
  await user.click(await screen.findByRole('button', { name: 'Review restore' }))
  expect(saveDefinition).not.toHaveBeenCalled()
  expect(screen.getByDisplayValue('Prior report')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  expect(saveDefinition).toHaveBeenCalledWith(
    { cases: [], programs: [{ ...program, content: '{"title":"Prior report"}' }], agents },
    expect.stringContaining('Restore'),
    2,
  )
})

it('leaves the catalog readable and disables changes for a viewer', () => {
  canWrite = false
  render(<ProgramsPage />)
  expect(screen.getByRole('button', { name: 'Clone' }).hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('button', { name: program.name }).hasAttribute('disabled')).toBe(false)
})

it('keeps form controls and Program JSON synchronized and rejects invalid settings', async () => {
  const user = userEvent.setup()
  render(<ProgramsPage />)
  await user.click(screen.getByRole('button', { name: 'Clone' }))
  await user.selectOptions(screen.getByLabelText('Accent'), 'teal')
  await user.click(screen.getByText('Program content JSON'))
  const json = screen.getByLabelText('Content JSON') as HTMLTextAreaElement
  expect(JSON.parse(json.value)).toEqual({ title: 'Default report', accent: 'teal' })
  await user.clear(json)
  await user.type(json, '{{"script":"unsupported"}')
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  expect(screen.getByRole('alert').textContent).toContain('Unknown setting')
  expect(saveDefinition).not.toHaveBeenCalled()
})
