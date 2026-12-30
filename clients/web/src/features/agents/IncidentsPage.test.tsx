// @vitest-environment jsdom
import { cleanup, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { Incident } from '../../generated'
import { IncidentsPage } from './IncidentsPage'

const api = { incidents: vi.fn(), incident: vi.fn() }
const navigate = vi.fn()
const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))
let route: { id?: string }
let eventTick: number
let isOwner: boolean
let base: Incident
vi.mock('../../workspace', () => ({
  useWorkspace: () => ({
    target: { id: 'a' },
    eventTick,
    revision: 5,
    api,
    navigate,
    route,
    isOwner,
    canWrite: true,
  }),
}))
beforeEach(() => {
  vi.resetAllMocks()
  route = { id: 'item' }
  eventTick = 0
  isOwner = true
  const now = new Date().toISOString()
  base = {
    id: 'item',
    target_id: 'a',
    revision: 2,
    run_id: 'run',
    job_id: 'job',
    status: 'awaiting_approval',
    title: 'Missing receipt',
    detail: 'Check cleanup',
    proposal: 'Verify the owned helper',
    actions: [
      {
        actor: 'Solver',
        command: 'propose',
        note: 'Verify the owned helper',
        created_at: now,
        digest: 'reviewed-digest',
        target_revision: 5,
        request_id: 'related',
      },
    ],
    resolution: '',
    created_at: now,
    updated_at: now,
  }
  api.incidents.mockImplementation(async () => [
    base,
    { ...base, id: 'other', target_id: 'b', title: 'Other Target' },
  ])
  api.incident.mockImplementation(async () => ({ ...base, revision: 3, status: 'approved' }))
})
afterEach(cleanup)

it('pins the incident and job without forwarding its notes or approving it', async () => {
  render(<IncidentsPage />)
  await userEvent.click(await screen.findByRole('button', { name: 'Ask Coordinator' }))
  expect(pick).toHaveBeenCalledExactlyOnceWith({
    target_id: base.target_id,
    revision: 5,
    page: 'incidents',
    kind: 'incident',
    key: base.id,
    run_id: base.run_id,
    job_id: base.job_id,
    column: '',
    config: {},
    dirty: false,
  })
  expect(navigate).toHaveBeenCalledExactlyOnceWith('incidents')
  expect(api.incident).not.toHaveBeenCalled()
})

it('presents the exact approval and only submits against the reviewed revision', async () => {
  const user = userEvent.setup()
  render(<IncidentsPage />)
  const inspector = within(await screen.findByRole('dialog'))
  expect(inspector.getAllByText(base.proposal)).toHaveLength(2)
  expect(inspector.getAllByText('reviewed-digest').length).toBeGreaterThan(0)
  expect(inspector.getByText('Receipt digest')).toBeTruthy()
  expect(inspector.getByText('Approval window ends')).toBeTruthy()
  await user.click(inspector.getByRole('button', { name: 'Approve proposal' }))
  expect(api.incident).not.toHaveBeenCalled()
  expect(inspector.getByText(/Approval cannot run commands/)).toBeTruthy()
  await user.click(inspector.getByRole('button', { name: 'Approve proposal' }))
  expect(api.incident).toHaveBeenCalledWith(
    base.id,
    { revision: 2, command: 'approve', note: '' },
    expect.any(AbortSignal),
  )
  expect(await inspector.findByText('Approved')).toBeTruthy()
  expect(inspector.getByText(/The action is manual/)).toBeTruthy()
  expect(inspector.queryByText('Approval window ends')).toBeNull()
  expect(screen.queryByText('Other Target')).toBeNull()
  await user.click(inspector.getByRole('button', { name: 'Open job' }))
  expect(navigate).toHaveBeenCalledWith('runs', 'run', 'job')
})

it('keeps owner controls disabled for operators, including in deep-linked incidents', async () => {
  isOwner = false
  render(<IncidentsPage />)
  expect(
    (await screen.findByRole('button', { name: 'Approve proposal' })).hasAttribute('disabled'),
  ).toBe(true)
  expect(screen.getByRole('button', { name: 'Deny proposal' }).hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('button', { name: 'Add note' }).hasAttribute('disabled')).toBe(false)
})

it('blocks approval after an intervening incident update without losing the draft', async () => {
  const user = userEvent.setup()
  const { rerender } = render(<IncidentsPage />)
  await user.click(await screen.findByRole('button', { name: 'Approve proposal' }))
  await user.type(screen.getByRole('textbox'), 'Reviewed')
  base = { ...base, revision: 3 }
  eventTick++
  rerender(<IncidentsPage />)
  expect(await screen.findByText(/Cancel and review/)).toBeTruthy()
  expect(screen.getByDisplayValue('Reviewed')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Approve proposal' }).hasAttribute('disabled')).toBe(
    true,
  )
  expect(api.incident).not.toHaveBeenCalled()
})

it('requires explicit verification before resolving quarantine', async () => {
  base = { ...base, status: 'open', proposal: '', actions: [] }
  const user = userEvent.setup()
  render(<IncidentsPage />)
  await user.click(await screen.findByRole('button', { name: 'Resolve incident' }))
  await user.type(screen.getByRole('textbox'), 'Ownership verified')
  expect(screen.getByRole('button', { name: 'Resolve incident' }).hasAttribute('disabled')).toBe(
    true,
  )
  await user.click(screen.getByRole('checkbox'))
  await user.click(screen.getByRole('button', { name: 'Resolve incident' }))
  await waitFor(() =>
    expect(api.incident).toHaveBeenCalledWith(
      'item',
      { revision: 2, command: 'resolve', note: 'Ownership verified' },
      expect.any(AbortSignal),
    ),
  )
})

it('can request a review of a closed incident without automatically calling an Agent', async () => {
  base = { ...base, status: 'resolved', resolution: 'Verified', proposal: '' }
  const user = userEvent.setup()
  render(<IncidentsPage />)
  await user.click(await screen.findByRole('button', { name: 'Request incident review' }))
  expect(screen.getByText(/This can call a model/)).toBeTruthy()
  expect(api.incident).not.toHaveBeenCalled()
  expect(screen.queryByRole('button', { name: 'Resolve incident' })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Request incident review' }))
  expect(api.incident).toHaveBeenCalledWith(
    'item',
    { revision: 2, command: 'review', note: '' },
    expect.any(AbortSignal),
  )
})
