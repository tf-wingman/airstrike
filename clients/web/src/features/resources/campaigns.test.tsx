// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { CampaignsPage } from './campaigns'
import { newCampaign, newHost } from './records'

const viewer = { ...newCampaign(), key: 'viewer', name: 'Viewer', when: { mode: ['read'] } }
const retired = { ...newCampaign(), key: 'legacy', name: 'Legacy', retired: true }
const definition = {
  campaigns: [viewer, retired],
  cases: [{ key: 'open', name: 'Open document' }],
  behaviors: [{ key: 'content', name: 'Read content' }],
  dimensions: [{ key: 'mode', name: 'Mode', values: ['read', 'write'] }],
  hosts: [{ ...newHost(), key: 'reader', name: 'Reader VM' }],
}
const preview = vi.fn()
const state = {
  target: { id: 'alpha' },
  snapshot: { definition },
  api: { preview },
  hasOlderRuns: false,
  loadOlderRuns: vi.fn(),
  runs: [
    {
      id: 'viewer-run',
      scope: { campaign: viewer.key },
      status: 'finished',
      created_at: '',
      job_count: 1,
      finished_jobs: 1,
    },
  ],
  route: { id: '', sub: '' },
  launch: vi.fn(),
  saveDefinition: vi.fn(),
  navigate: vi.fn(),
  revision: 1,
  canWrite: true,
  isOwner: false,
}
vi.mock('../../workspace', () => ({ useWorkspace: () => state }))
const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))

beforeEach(() => {
  vi.clearAllMocks()
  state.hasOlderRuns = false
  state.route = { id: '', sub: '' }
  preview.mockResolvedValue({
    target_id: 'alpha',
    definition,
    assignments: [{ case: 'open', blocked: '' }],
    obligations: [{ disposition: 'selected' }],
    warnings: [],
    truncated: false,
    revision: 1,
  })
})
afterEach(cleanup)

it('pins a retired campaign without restoring it or starting a run', async () => {
  state.route.id = retired.key
  render(<CampaignsPage />)
  await userEvent.click(screen.getByRole('button', { name: 'Ask in chat' }))
  expect(pick).toHaveBeenCalledWith(
    expect.objectContaining({
      target_id: 'alpha',
      revision: 1,
      page: 'campaigns',
      kind: 'campaign',
      key: retired.key,
      enabled: false,
    }),
  )
  expect(state.navigate).toHaveBeenCalledWith('campaigns')
  expect(state.launch).not.toHaveBeenCalled()
  expect(state.saveDefinition).not.toHaveBeenCalled()
})

it('shows the last run state and scopes each campaign action to its row', async () => {
  const user = userEvent.setup()
  render(<CampaignsPage />)
  const table = within(screen.getByRole('table', { name: 'Campaigns' }))
  expect(table.getByText('Last run finished')).toBeTruthy()
  await user.click(table.getByRole('button', { name: 'Start run for Legacy' }))
  expect(state.launch).not.toHaveBeenCalled()
  await user.click(table.getByRole('button', { name: 'Start run for Viewer' }))
  expect(state.launch).toHaveBeenCalledWith({ campaign_id: 'viewer' })
})

it('distinguishes the origin of a saved campaign from its manual copy', async () => {
  const user = userEvent.setup()
  const original = state.snapshot
  state.snapshot = {
    definition: {
      ...definition,
      campaigns: [
        { ...viewer, origin: 'inferred' },
        { ...retired, origin: 'approved' },
      ],
    },
  }
  try {
    const view = render(<CampaignsPage />)
    const table = within(screen.getByRole('table', { name: 'Campaigns' }))
    expect(table.getByText('Approved')).toBeTruthy()
    await user.type(screen.getByLabelText('Search campaigns'), 'inferred')
    expect(table.getByText('Inferred')).toBeTruthy()
    expect(table.queryByText('Approved')).toBeNull()

    state.route.id = viewer.key
    view.rerender(<CampaignsPage />)
    const drawer = within(screen.getByRole('dialog'))
    expect(drawer.getByText('Inferred')).toBeTruthy()
    state.route.sub = '~edit'
    view.rerender(<CampaignsPage />)
    expect(screen.getByText(/inferred campaign sets its origin to Manual/)).toBeTruthy()
    state.route.sub = '~copy'
    view.rerender(<CampaignsPage />)
    expect(screen.queryByText(/sets its origin/)).toBeNull()
    await user.click(screen.getByRole('button', { name: 'JSON' }))
    const json = screen.getByLabelText('Campaign JSON') as HTMLTextAreaElement
    expect(JSON.parse(json.value)).not.toHaveProperty('origin')
  } finally {
    state.snapshot = original
  }
})

it('can load older matches from either the campaign list or a scoped drawer', async () => {
  const user = userEvent.setup()
  const original = state.runs
  state.hasOlderRuns = true
  state.runs = Array.from({ length: 200 }, (_, index) => ({
    ...original[0],
    id: 'recent-' + index,
    scope: { campaign: '' },
  }))
  try {
    const view = render(<CampaignsPage />)
    const table = within(screen.getByRole('table', { name: 'Campaigns' }))
    expect(table.queryByText('No runs')).toBeNull()
    expect(table.getAllByText('No recent run').length).toBeGreaterThan(0)
    await user.click(screen.getByRole('button', { name: 'Load older runs' }))
    expect(state.loadOlderRuns).toHaveBeenCalledOnce()

    state.route.id = viewer.key
    view.rerender(<CampaignsPage />)
    const drawer = within(screen.getByRole('dialog'))
    expect(drawer.getByText('No recent run for this campaign.')).toBeTruthy()
    expect(drawer.getByText('200 most recent runs loaded')).toBeTruthy()
    await user.click(drawer.getByRole('button', { name: 'Load older runs' }))
    expect(state.loadOlderRuns).toHaveBeenCalledTimes(2)

    state.runs = [...state.runs, ...original]
    state.hasOlderRuns = false
    view.rerender(<CampaignsPage />)
    expect(drawer.queryByText('Load older runs')).toBeNull()
    expect(table.getByText('Last run finished')).toBeTruthy()
    await user.click(drawer.getByRole('button', { name: /^viewer-run/ }))
    expect(state.navigate).toHaveBeenCalledWith('runs', 'viewer-run')
  } finally {
    state.runs = original
  }
})

it('saves a reusable case, behavior and configuration intersection on creation', async () => {
  const user = userEvent.setup()
  state.route.id = '~new'
  render(<CampaignsPage />)
  const dialog = within(screen.getByRole('dialog'))
  await user.type(dialog.getByLabelText('Name'), 'Review')
  await user.selectOptions(dialog.getByLabelText('Coverage policy'), 'change')
  expect(dialog.getByText(/Authors mark the affected cases/)).toBeTruthy()
  await user.selectOptions(dialog.getByLabelText('Coverage policy'), 'pairwise')
  expect(dialog.getByText(/Cover feasible pairs/)).toBeTruthy()
  for (const name of [/Open document/, /Read content/, /^read$/]) {
    await user.click(dialog.getByRole('checkbox', { name }))
  }
  await user.click(dialog.getByRole('button', { name: 'Add campaign' }))
  expect(state.saveDefinition).toHaveBeenCalledWith(
    {
      ...definition,
      campaigns: [
        ...definition.campaigns,
        {
          ...newCampaign(),
          name: 'Review',
          key: 'review',
          cases: ['open'],
          behaviors: ['content'],
          when: { mode: ['read'] },
          policy: 'pairwise',
        },
      ],
    },
    'Add campaign review',
    1,
  )
})

it('requests the real planned intersection and narrows one launch without editing the campaign', async () => {
  const user = userEvent.setup()
  state.route.id = viewer.key
  render(<CampaignsPage />)
  const dialog = within(screen.getByRole('dialog'))
  expect(await dialog.findByText('Open document')).toBeTruthy()
  expect(dialog.queryByText(/omitted combination/)).toBeNull()
  await user.selectOptions(dialog.getByLabelText('Test host'), 'reader')
  expect(preview).toHaveBeenLastCalledWith(
    expect.objectContaining({ campaign: viewer.key, host: 'reader', policy: null }),
    expect.any(AbortSignal),
  )
  expect(await dialog.findByText('Open document')).toBeTruthy()
  await user.click(dialog.getByRole('button', { name: 'Start run' }))
  expect(state.launch).toHaveBeenCalledWith({ campaign_id: viewer.key, host_id: 'reader' })
  await user.click(dialog.getByRole('button', { name: /^viewer-run/ }))
  expect(state.navigate).toHaveBeenCalledWith('runs', 'viewer-run')
  expect(state.saveDefinition).not.toHaveBeenCalled()
})

it('distinguishes a truncated campaign preview from a complete selection with no jobs', async () => {
  state.route.id = viewer.key
  preview.mockResolvedValueOnce({
    target_id: 'alpha',
    definition,
    revision: 1,
    assignments: [],
    obligations: [],
    warnings: [],
    truncated: true,
  })
  render(<CampaignsPage />)
  expect(await screen.findByText(/preview one configuration slice/)).toBeTruthy()
  expect(screen.queryByText(/No jobs match/)).toBeNull()
  expect(state.launch).not.toHaveBeenCalled()
})

it('keeps retired campaigns inspectable without launching or previewing', async () => {
  const user = userEvent.setup()
  state.route.id = retired.key
  render(<CampaignsPage />)
  const dialog = within(screen.getByRole('dialog'))
  expect(dialog.getByText('Manual')).toBeTruthy()
  await user.click(dialog.getByRole('button', { name: 'Start run' }))
  expect(preview).not.toHaveBeenCalled()
  expect(state.launch).not.toHaveBeenCalled()
  await user.click(dialog.getByRole('button', { name: 'Duplicate' }))
  expect(state.navigate).toHaveBeenCalledWith('campaigns', 'legacy', '~copy')
})

it('groups planner omission reasons and explains when no jobs match', async () => {
  const user = userEvent.setup()
  state.route.id = viewer.key
  preview.mockResolvedValueOnce({
    target_id: 'alpha',
    definition,
    revision: 1,
    assignments: [],
    obligations: [
      { disposition: 'unselected', reason: 'Outside the selected host' },
      { disposition: 'unselected', reason: 'Outside the selected host' },
      { disposition: 'excluded', reason: 'Unsupported configuration' },
    ],
    warnings: [],
  })
  render(<CampaignsPage />)
  const dialog = within(screen.getByRole('dialog'))
  await user.click(await dialog.findByText('3 omitted combinations'))
  expect(dialog.getByText('2 · Unselected · Outside the selected host')).toBeTruthy()
  expect(dialog.getByText('1 · Excluded · Unsupported configuration')).toBeTruthy()
  expect(dialog.getByText(/No jobs match/)).toBeTruthy()
})

it('pages saved case and behavior selectors independently of the resolved preview', async () => {
  const user = userEvent.setup()
  const original = state.snapshot
  const cases = Array.from({ length: 13 }, (_, i) => ({ key: 'flow-' + i, name: 'Flow ' + i }))
  const behaviors = Array.from({ length: 16 }, (_, i) => ({ key: 'step-' + i, name: 'Step ' + i }))
  const campaign = {
    ...retired,
    cases: cases.map((c) => c.key),
    behaviors: behaviors.map((b) => b.key),
  }
  state.snapshot = { definition: { ...definition, cases, behaviors, campaigns: [campaign] } }
  state.route.id = campaign.key
  try {
    render(<CampaignsPage />)
    const dialog = within(screen.getByRole('dialog'))
    expect(dialog.getByText('Saved cases 1–12 of 13')).toBeTruthy()
    expect(dialog.getByText('Saved expected behaviors 1–12 of 16')).toBeTruthy()
    expect(dialog.queryByRole('button', { name: 'Flow 12' })).toBeNull()
    await user.click(dialog.getByLabelText('Next saved expected behaviors'))
    expect(dialog.getByText('Saved expected behaviors 13–16 of 16')).toBeTruthy()
    await user.click(dialog.getByLabelText('Next saved cases'))
    await user.click(dialog.getByRole('button', { name: 'Flow 12' }))
    expect(state.navigate).toHaveBeenCalledWith('cases', 'flow-12')
  } finally {
    state.snapshot = original
  }
})

it('does not display a stale plan as current', async () => {
  preview.mockResolvedValueOnce({ target_id: 'alpha', revision: 2 })
  state.route.id = viewer.key
  render(<CampaignsPage />)
  expect(await screen.findByText(/target changed/)).toBeTruthy()
})

it('rejects a preview for another target even at the same revision', async () => {
  preview.mockResolvedValueOnce({ target_id: 'beta', revision: 1 })
  state.route.id = viewer.key
  render(<CampaignsPage />)
  expect(await screen.findByText(/another target/)).toBeTruthy()
})
