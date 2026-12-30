// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { HostsPage } from './hosts'
import { newHost, newResource } from './records'

const hosts = [
  { ...newHost(), name: 'Test VM', key: 'reader', binding: 'linux', capacity: { cores: 4 } },
  { ...newHost(), name: 'Builder', key: 'builder', build: true, test: false },
]
const volume = {
  ...newResource(),
  name: 'Volume',
  key: 'scratch',
  unit: 'GiB',
  capacity: 64,
  kind: 'disk',
  hosts: ['reader', 'builder'],
}
const definition = {
  hosts,
  resources: [volume],
  cases: [{ key: 'open', name: 'Open document', claims: { scratch: 12, cores: 2 }, hosts: [] }],
}
const summary = {
  target_id: 'alpha',
  id: 'build',
  revision: 4,
  created_at: '',
  status: 'running',
  hosts: ['reader', 'builder'],
  scope: { host: '' },
  finished_jobs: 0,
  job_count: 1,
}
const latestRun = {
  ...summary,
  plan: { definition, assignments: [{ key: 'read-1', case: 'open' }] },
  jobs: [
    {
      id: 'job-1',
      status: 'running',
      assignment_key: 'read-1',
      host: 'reader',
      build_host: 'builder',
      trials: [],
    },
  ],
}
const state = {
  target: { id: 'alpha', archived: false },
  snapshot: { definition },
  route: { id: '', sub: '' },
  runs: [] as (typeof summary)[],
  openRuns: undefined as (typeof summary)[] | undefined,
  hasOlderRuns: false,
  loadOlderRuns: vi.fn(),
  latestRun: null as typeof latestRun | null,
  api: { probe: vi.fn(), incidents: vi.fn(), run: vi.fn() },
  bindings: [
    {
      name: 'Linux runner',
      key: 'linux',
      enabled: true,
      transport: 'local',
      platform: 'linux',
      architecture: '',
      commands: ['compile'],
      origins: [],
      browser: true,
      sandbox: true,
    },
  ],
  navigate: vi.fn(),
  launch: vi.fn(),
  saveDefinition: vi.fn(),
  revision: 7,
  canWrite: true,
  isOwner: true,
}
vi.mock('../../workspace', () => ({ useWorkspace: () => state }))
const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))
beforeEach(() => {
  vi.clearAllMocks()
  state.target = { id: 'alpha', archived: false }
  state.route = { id: '', sub: '' }
  state.revision = 7
  state.runs = []
  state.openRuns = undefined
  state.hasOlderRuns = false
  state.latestRun = null
  state.api.incidents.mockResolvedValue([])
  state.isOwner = true
})
afterEach(cleanup)

it.each([
  { kind: 'host', item: hosts[0], id: 'reader', sub: '' },
  { kind: 'resource', item: volume, id: '~resource', sub: 'scratch' },
])(
  'pins the exact $kind before closing its drawer without editing or launching',
  async ({ kind, item, id, sub }) => {
    state.route = { id, sub }
    render(<HostsPage />)
    await userEvent.click(screen.getByRole('button', { name: 'Ask in chat' }))
    expect(pick).toHaveBeenCalledWith({
      target_id: 'alpha',
      revision: 7,
      page: 'hosts',
      kind,
      key: item.key,
      enabled: !item.disabled,
      config: {},
      column: '',
      dirty: false,
    })
    expect(state.navigate).toHaveBeenCalledWith('hosts')
    expect(state.saveDefinition).not.toHaveBeenCalled()
    expect(state.launch).not.toHaveBeenCalled()
  },
)

it('surfaces local capacity and scopes the host row action to a test host', async () => {
  render(<HostsPage />)
  const tree = within(screen.getByRole('table', { name: 'Host tree' }))
  expect(screen.getByText('2 hosts · 1 shared resource')).toBeTruthy()
  expect(tree.getByText('1 shared resource · cores 4')).toBeTruthy()
  const builder = tree.getByRole('button', { name: 'Start run on Builder' }) as HTMLButtonElement
  expect(builder.disabled).toBe(true)
  await userEvent.setup().click(tree.getByRole('button', { name: 'Start run on Test VM' }))
  expect(state.launch).toHaveBeenCalledWith({ host_id: 'reader' })
})

it('shows and filters host and shared resource origins without altering record links', async () => {
  const user = userEvent.setup()
  const original = state.snapshot
  state.snapshot = {
    definition: {
      ...definition,
      hosts: [{ ...hosts[0], origin: 'inferred' }, hosts[1]],
      resources: [{ ...volume, origin: 'approved' }],
    },
  }
  try {
    const view = render(<HostsPage />)
    const search = screen.getByLabelText('Search inventory')
    await user.type(search, 'inferred')
    expect(screen.getByText('Inferred')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Builder' })).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Test VM' }))
    expect(state.navigate).toHaveBeenCalledWith('hosts', 'reader')
    state.route.id = 'reader'
    view.rerender(<HostsPage />)
    expect(within(screen.getByRole('dialog')).getByText('Inferred')).toBeTruthy()

    state.route.id = ''
    view.rerender(<HostsPage />)
    await user.click(screen.getByRole('button', { name: 'Resources' }))
    await user.clear(search)
    await user.type(search, 'approved')
    expect(screen.getByText('Approved')).toBeTruthy()
    state.route = { id: '~resource', sub: volume.key }
    view.rerender(<HostsPage />)
    const drawer = within(screen.getByRole('dialog'))
    expect(drawer.getByText('Approved')).toBeTruthy()
    await user.click(drawer.getByRole('button', { name: 'Edit' }))
    expect(screen.getByText(/approved resource sets its origin to Manual/)).toBeTruthy()
  } finally {
    state.snapshot = original
  }
})

it('clears a draft when the target changes at an identical revision', async () => {
  const user = userEvent.setup()
  state.route.id = '~new'
  const mounted = render(<HostsPage />)
  await user.type(screen.getByLabelText('Name'), 'Private host')
  state.target = { id: 'beta', archived: false }
  mounted.rerender(<HostsPage />)
  expect((screen.getByLabelText('Name') as HTMLInputElement).value).toBe('')
})

it('keeps key-only imported declarations reachable by keyboard', async () => {
  const original = state.snapshot
  state.snapshot = { definition: { ...definition, hosts: [{ ...hosts[0], name: '' }] } }
  try {
    render(<HostsPage />)
    const link = screen.getByRole('button', { name: 'reader' })
    link.focus()
    await userEvent.setup().keyboard('{Enter}')
    expect(state.navigate).toHaveBeenCalledWith('hosts', 'reader')
  } finally {
    state.snapshot = original
  }
})

it('offers inspection but forbids changes on archived targets even to an owner', () => {
  state.target.archived = true
  state.route.id = 'reader'
  render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(drawer.getByText('Manual')).toBeTruthy()
  for (const name of ['Edit', 'Remove', 'Probe host', 'Start run', 'Add resource']) {
    const control = drawer.getByRole('button', { name }) as HTMLButtonElement
    expect(control.disabled).toBe(true)
    expect(control.title).toContain('archived')
  }
})

it('identifies drift and links shadowed host capacity to the shared resource', async () => {
  const original = state.snapshot
  state.route.id = 'reader'
  state.snapshot = {
    definition: {
      ...definition,
      hosts: [{ ...hosts[0], platform: 'windows' }],
      resources: [{ ...volume, key: 'cores', name: 'Shared cores' }],
    },
  }
  try {
    render(<HostsPage />)
    const drawer = within(screen.getByRole('dialog'))
    expect(drawer.getByText('Profile mismatch')).toBeTruthy()
    expect(drawer.getByText(/profile expects platform linux/)).toBeTruthy()
    expect((drawer.getByRole('button', { name: 'Probe host' }) as HTMLButtonElement).disabled).toBe(
      true,
    )
    await userEvent
      .setup()
      .click(drawer.getByRole('button', { name: 'Shared cores takes precedence' }))
    expect(state.navigate).toHaveBeenCalledWith('hosts', '~resource', 'cores')
  } finally {
    state.snapshot = original
  }
})

it('exposes the same shared resource through the tree, list and matrix', async () => {
  const user = userEvent.setup()
  render(<HostsPage />)
  await user.click(screen.getByRole('button', { name: 'Expand Test VM resources' }))
  await user.click(screen.getByRole('button', { name: 'Volume' }))
  expect(state.navigate).toHaveBeenCalledWith('hosts', '~resource', 'scratch')
  await user.click(screen.getByRole('button', { name: 'Resources' }))
  expect(screen.getAllByText('64 GiB')).toHaveLength(1)
  await user.click(screen.getByRole('button', { name: 'Matrix' }))
  expect(screen.getAllByRole('button', { name: /Volume on .+, attached/ })).toHaveLength(2)
  await user.type(screen.getByLabelText('Search inventory'), 'reader')
  await user.click(screen.getByRole('button', { name: 'Test VM cores 4' }))
  expect(state.navigate).toHaveBeenLastCalledWith('hosts', 'reader')
})

it('only probes on demand and permits operators to pin a test host', async () => {
  const user = userEvent.setup()
  state.route.id = 'reader'
  state.isOwner = false
  state.api.probe.mockResolvedValueOnce({
    available: true,
    host: 'reader',
    message: 'Profile verified',
    platform: 'linux',
    architecture: 'arm64',
    observed_at: '2026-01-01T00:00:00Z',
  })
  render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(state.api.probe).not.toHaveBeenCalled()
  expect(drawer.getByText('compile')).toBeTruthy()
  expect((drawer.getByRole('button', { name: 'Edit' }) as HTMLButtonElement).disabled).toBe(true)
  await user.click(drawer.getByRole('button', { name: 'Probe host' }))
  expect(state.api.probe).toHaveBeenCalledExactlyOnceWith({ host: 'reader' })
  expect(await drawer.findByText('Profile verified')).toBeTruthy()
  await user.click(drawer.getByRole('button', { name: 'Start run' }))
  expect(state.launch).toHaveBeenCalledWith({ host_id: 'reader' })
})

it('keeps the latest probe when an older revision responds late', async () => {
  const user = userEvent.setup()
  state.route.id = 'reader'
  let finish!: () => void
  const pending = new Promise<void>((resolve) => {
    finish = resolve
  })
  state.api.probe
    .mockImplementationOnce(async () => {
      await pending
      throw new Error('Previous profile timed out')
    })
    .mockResolvedValueOnce({
      available: true,
      host: 'reader',
      message: 'New profile verified',
      observed_at: '2026-01-01T00:00:00Z',
    })
  const mounted = render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  await user.click(drawer.getByRole('button', { name: 'Probe host' }))
  state.revision++
  mounted.rerender(<HostsPage />)
  await user.click(drawer.getByRole('button', { name: 'Probe host' }))
  expect(await drawer.findByText('New profile verified')).toBeTruthy()
  await act(async () => {
    finish()
  })
  expect(drawer.getByText('New profile verified')).toBeTruthy()
})

it('shows current job usage and links to the specific job, including the builder', async () => {
  const user = userEvent.setup()
  state.route.id = 'builder'
  state.runs = [summary]
  state.latestRun = latestRun
  render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  await user.click(await drawer.findByRole('button', { name: /Open document/ }))
  expect(state.navigate).toHaveBeenCalledWith('runs', 'build', 'job-1')
  expect(drawer.getByText('12 reserved · 52 free')).toBeTruthy()
  expect((drawer.getByRole('button', { name: 'Start run' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
  await user.click(drawer.getByRole('button', { name: 'Remove' }))
  expect(screen.getByText(/Finish current work/)).toBeTruthy()
  expect(screen.getByText(/Update these references/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Remove host' }))
  expect(state.saveDefinition).not.toHaveBeenCalled()
})

it('confirms removal of an unreferenced host against the displayed revision', async () => {
  const user = userEvent.setup()
  state.route.id = 'builder'
  const original = state.snapshot
  state.snapshot = { definition: { ...definition, resources: [] } }
  try {
    render(<HostsPage />)
    await user.click(screen.getByRole('button', { name: 'Remove' }))
    await user.click(screen.getByRole('button', { name: 'Remove host' }))
    expect(state.saveDefinition).toHaveBeenCalledWith(
      { ...definition, hosts: [hosts[0]], resources: [] },
      'Remove host builder',
      7,
    )
  } finally {
    state.snapshot = original
  }
})

it('loads historical jobs on demand and filters to primary or supporting host assignments', async () => {
  const user = userEvent.setup()
  state.route.id = 'builder'
  state.runs = [{ ...summary, status: 'finished' }]
  state.api.run.mockResolvedValueOnce({
    ...latestRun,
    jobs: [
      { ...latestRun.jobs[0], status: 'finished' },
      { ...latestRun.jobs[0], id: 'other', status: 'finished', build_host: '' },
    ],
  })
  render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(state.api.run).not.toHaveBeenCalled()
  await user.click(drawer.getByRole('button', { name: 'Show jobs for build' }))
  expect(state.api.run).toHaveBeenCalledExactlyOnceWith('build', expect.any(AbortSignal))
  const link = await drawer.findByRole('button', { name: /Open document.*job-1/ })
  expect(drawer.queryByText('other')).toBeNull()
  await user.click(link)
  expect(state.navigate).toHaveBeenCalledWith('runs', 'build', 'job-1')
})

it('refreshes occupied jobs only when a run or incident revision changes', async () => {
  state.route.id = 'reader'
  state.runs = [summary]
  state.api.run.mockResolvedValue(latestRun)
  const view = render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(await drawer.findByText(/12 reserved/)).toBeTruthy()
  expect(state.api.run).toHaveBeenCalledOnce()
  state.runs = [{ ...summary }]
  view.rerender(<HostsPage />)
  await waitFor(() => expect(state.api.incidents).toHaveBeenCalledTimes(2))
  expect(state.api.run).toHaveBeenCalledOnce()

  state.api.incidents.mockResolvedValueOnce([
    {
      id: 'issue',
      revision: 1,
      target_id: 'alpha',
      run_id: 'build',
      job_id: 'job-1',
      status: 'open',
    },
  ])
  state.runs = [{ ...summary }]
  view.rerender(<HostsPage />)
  await waitFor(() => expect(state.api.run).toHaveBeenCalledTimes(2))
  state.runs = [{ ...summary, revision: 5 }]
  state.api.run.mockResolvedValueOnce({ ...latestRun, revision: 5, jobs: [] })
  view.rerender(<HostsPage />)
  expect(await drawer.findByText(/No active jobs/)).toBeTruthy()
  expect(state.api.run).toHaveBeenCalledTimes(3)
})

function recentRuns() {
  return Array.from({ length: 200 }, (_, index) => ({
    ...summary,
    id: 'recent-' + index,
    hosts: ['other'],
    status: 'finished',
  }))
}

it('distinguishes a partial host history from a host with no runs', async () => {
  state.route.id = 'reader'
  state.runs = recentRuns()
  state.hasOlderRuns = true
  state.openRuns = []
  const view = render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(drawer.getByText('No recent run for this host.')).toBeTruthy()
  expect(drawer.getByText('200 most recent runs loaded')).toBeTruthy()
  expect(drawer.queryByText(/No runs/)).toBeNull()
  await userEvent.setup().click(drawer.getByRole('button', { name: 'Load older runs' }))
  expect(state.loadOlderRuns).toHaveBeenCalledOnce()

  state.runs = [...state.runs, { ...summary, status: 'finished' }]
  state.hasOlderRuns = false
  view.rerender(<HostsPage />)
  expect(drawer.getByLabelText('Show jobs for build')).toBeTruthy()
  expect(drawer.queryByText('Load older runs')).toBeNull()
})

it('counts a stopped attempt beyond the loaded history and releases it when the open set changes', async () => {
  state.route.id = 'reader'
  state.runs = recentRuns()
  state.hasOlderRuns = true
  state.openRuns = [{ ...summary, status: 'stopped' }]
  state.api.run.mockResolvedValueOnce({
    ...latestRun,
    status: 'stopped',
    jobs: [
      {
        ...latestRun.jobs[0],
        status: 'stopped',
        trials: [{ attempts: [{ status: 'stopped' }] }],
      },
    ],
  })
  const view = render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(await drawer.findByText('12 reserved · 52 free')).toBeTruthy()
  expect(drawer.getByText('1 reserved · 0 free')).toBeTruthy()
  expect(state.api.run).toHaveBeenCalledExactlyOnceWith('build', expect.any(AbortSignal))
  state.openRuns = []
  view.rerender(<HostsPage />)
  expect(await drawer.findByText('0 reserved · 64 free')).toBeTruthy()
  expect(state.api.run).toHaveBeenCalledOnce()
})

it('hides outdated free counts while a newly visible reservation is being fetched', async () => {
  state.route.id = 'reader'
  state.runs = recentRuns()
  state.hasOlderRuns = true
  state.openRuns = []
  const view = render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(await drawer.findByText('0 reserved · 64 free')).toBeTruthy()

  state.openRuns = [summary]
  state.api.run.mockResolvedValueOnce(latestRun)
  view.rerender(<HostsPage />)
  expect(drawer.queryByText('0 reserved · 64 free')).toBeNull()
  expect(drawer.getByText('Checking jobs…')).toBeTruthy()
  expect(await drawer.findByText('12 reserved · 52 free')).toBeTruthy()
})

it('checks incidents outside both the open set and recent history before showing free capacity', async () => {
  state.route.id = 'reader'
  state.runs = recentRuns()
  state.hasOlderRuns = true
  state.openRuns = []
  const incident = {
    id: 'ticket',
    revision: 1,
    target_id: 'alpha',
    run_id: 'build',
    job_id: 'job-1',
    status: 'open',
  }
  state.api.incidents.mockResolvedValue([incident])
  state.api.run.mockResolvedValueOnce({
    ...latestRun,
    status: 'error',
    jobs: [{ ...latestRun.jobs[0], status: 'error', quarantined: true }],
  })
  const view = render(<HostsPage />)
  const drawer = within(screen.getByRole('dialog'))
  expect(await drawer.findByText('12 reserved · Quarantined')).toBeTruthy()
  expect(drawer.getByRole('button', { name: 'Review quarantine' })).toBeTruthy()
  state.openRuns = []
  view.rerender(<HostsPage />)
  await waitFor(() => expect(state.api.incidents).toHaveBeenCalledTimes(2))
  expect(state.api.run).toHaveBeenCalledOnce()

  state.api.incidents.mockResolvedValue([{ ...incident, revision: 2, status: 'resolved' }])
  state.openRuns = []
  view.rerender(<HostsPage />)
  expect(await drawer.findByText('0 reserved · 64 free')).toBeTruthy()
  expect(drawer.queryByRole('button', { name: 'Review quarantine' })).toBeNull()
})

it('preserves claims and warns about placement when removing a resource', async () => {
  const user = userEvent.setup()
  state.route = { id: '~resource', sub: volume.key }
  render(<HostsPage />)
  await user.click(screen.getByRole('button', { name: 'Remove' }))
  expect(screen.getByText(/keep their claims/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Remove resource' }))
  expect(state.saveDefinition).toHaveBeenCalledWith(
    { ...definition, resources: [] },
    'Remove resource scratch',
    7,
  )
})

it('pages both matrix axes and keeps the full counts visible', async () => {
  const user = userEvent.setup()
  const original = state.snapshot
  state.snapshot = {
    definition: {
      ...definition,
      hosts: Array.from({ length: 17 }, (_, i) => ({
        ...hosts[1],
        key: 'h-' + i,
        name: 'Host ' + i,
      })),
      resources: Array.from({ length: 50 }, (_, i) => ({
        ...volume,
        key: 'v-' + i,
        name: 'Disk ' + i,
        hosts: [],
      })),
    },
  }
  try {
    render(<HostsPage />)
    await user.click(screen.getByRole('button', { name: 'Matrix' }))
    expect(screen.getByText('Resources 1–40 of 50')).toBeTruthy()
    expect(screen.getByText('Hosts 1–12 of 17')).toBeTruthy()
    await user.click(screen.getByLabelText('Next resources'))
    await user.click(screen.getByLabelText('Next hosts'))
    expect(screen.getByLabelText('Disk 49 on Host 16, attached')).toBeTruthy()
    expect(screen.queryByLabelText('Disk 0 on Host 0, attached')).toBeNull()
  } finally {
    state.snapshot = original
  }
})
