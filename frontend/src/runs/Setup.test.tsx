// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { page } from './testPage'
import { Setup } from './Setup'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const selection = { purpose: 'merge', selected: [{ case_id: 'edit', variant_id: 'owner' }], targets: ['host'] }
const source = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678'

async function setup(action: string, write?: () => Promise<Response>, issues: string[] = []) {
  const user = userEvent.setup()
  const props = page({ action })
  props.product.source = '/work/source'
  props.product.source_revision = source
  props.product.inputs = [
    { kind: 'service', location: 'https://service.example', description: '' },
    { kind: 'application', location: 'Desktop build 7', description: '' },
    { kind: 'package', location: '/work/package', description: '' },
  ]
  const changes: { path: string; body: Record<string, unknown> }[] = []
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path === '/api/targets') return Response.json([
      { id: 'host', build: '2.3', runners: ['playwright'] },
      { id: 'other', build: '2.4', runners: ['pytest'] },
    ])
    if (path === '/api/projects/sample/tree') return Response.json({
      revision: 'visible', suites: [], accepted: {}, bindings: [], profiles: [], issues,
      cases: [{ id: 'edit', revision: 2, title: 'Edit', variants: [{ id: 'owner' }, { id: 'reader' }] }],
    })
    changes.push({ path, body: JSON.parse(String(init.body)) })
    if (write) return write()
    if (action === 'new' && changes.length === 1) throw new Error('Connection lost')
    return Response.json({ id: 'created' })
  }))
  const { unmount } = render(<Setup {...props} />)
  const host = await screen.findByLabelText(/host/)
  expect(screen.queryByLabelText(/other/)).toBeNull()
  await user.click(host)
  await user.selectOptions(screen.getByLabelText('Run purpose'), 'merge')
  await user.click(screen.getByLabelText('edit/owner'))
  expect(changes).toEqual([])
  return { user, changes, navigate: props.navigate, refresh: props.refresh, unmount }
}

it('finds a repository issue beyond the visible page without submitting a ready run', async () => {
  const issues = Array.from({ length: 537 }, (_, i) => 'Missing revision ' + i)
  const { user, changes } = await setup('new', undefined, issues)
  const summary = screen.getByText('Repository issues · 537')
  expect(summary.closest('details')?.open).toBe(false)
  await user.click(summary)
  expect(screen.getAllByRole('listitem')).toHaveLength(30)
  await user.click(screen.getByRole('button', { name: 'Next repository issues' }))
  expect(screen.getByText('Missing revision 30')).toBeTruthy()
  await user.type(screen.getByLabelText('Search repository issues'), '536{Enter}')
  expect(screen.getByText('Missing revision 536')).toBeTruthy()
  expect(screen.getByLabelText<HTMLInputElement>('edit/owner').checked).toBe(true)
  expect(changes).toEqual([])
})

it('starts the selected revision explicitly and reuses the request ID after an uncertain response', async () => {
  const { user, changes, navigate } = await setup('new')
  expect(screen.getByText('a1b2c3d4e5f6').title).toBe(source)
  for (const text of ['/work/source', 'https://service.example', 'Desktop build 7', '/work/package']) {
    expect(screen.getByText(text)).toBeTruthy()
  }
  expect(screen.getByText(/do not grant network access/).textContent).toContain('local packages supplied by the operator')
  const run = screen.getByRole('button', { name: 'Run now' })
  await user.click(run)
  expect(await screen.findByRole('alert')).toBeTruthy()
  await user.click(run)
  await waitFor(() => expect(navigate).toHaveBeenCalledWith('runs', { run: 'created' }))
  expect(changes[0]).toEqual({
    path: '/api/projects/sample/runs',
    body: { ...selection, base: 'visible', expected_source_revision: source, request_id: expect.any(String) },
  })
  expect(changes[1]).toEqual(changes[0])
})

it('offers refresh on revision conflict without automatically resending the run', async () => {
  const { user, changes, refresh } = await setup('new', async () => Response.json({ error: 'Changed' }, { status: 409 }))
  await user.click(screen.getByText('Run now'))
  await user.click(await screen.findByText('Refresh selection'))
  expect(refresh).toHaveBeenCalledOnce()
  expect(changes).toHaveLength(1)
})

it.each([true, false])('keeps the manual design until the user loads newer tests (from Suites %s)', async linked => {
  const user = userEvent.setup()
  const props = page(linked ? { action: 'new', case_id: 'edit', variant: 'owner', revision: 'old' } : { action: 'new' })
  let head = linked ? 'next' : 'old'
  const start = vi.fn()
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/targets')) return Response.json([{ id: 'host', build: '4', runners: ['pytest'] }])
    if (path.includes('/tree')) {
      const revision = new URLSearchParams(path.split('?')[1]).get('revision') || head
      return Response.json({
        revision, head, profiles: [], bindings: [], suites: [], accepted: {},
        cases: [{ id: 'edit', revision: revision === 'old' ? 1 : 2, title: 'Edit', variants: [{ id: 'owner' }] }],
      })
    }
    start(JSON.parse(String(init.body)))
    return Response.json({ id: 'started' })
  }))
  const { rerender } = render(<Setup {...props} />)
  await user.click(await screen.findByLabelText(/host/))
  await user.selectOptions(screen.getByLabelText('Run purpose'), 'merge')
  if (!linked) {
    await user.click(screen.getByLabelText('edit/owner'))
    head = 'next'
    rerender(<Setup {...props} refreshKey={1} />)
  }
  const latest = await screen.findByText('Load latest tests')
  expect(screen.getByText('edit · r1')).toBeTruthy()
  expect(screen.getByLabelText<HTMLInputElement>('edit/owner').checked).toBe(true)
  const run = screen.getByRole<HTMLButtonElement>('button', { name: 'Run now' })
  expect(run.disabled).toBe(true)
  await user.click(latest)
  await screen.findByText('edit · r2')
  expect(start).not.toHaveBeenCalled()
  await user.click(run)
  expect(start).toHaveBeenCalledWith(expect.objectContaining({ ...selection, base: 'next' }))
})

it('ignores a late start reply after leaving the run editor', async () => {
  let send!: (value: Response) => void
  const response = new Promise<Response>(resolve => { send = resolve })
  const { user, navigate, unmount } = await setup('new', () => response)
  await user.click(screen.getByText('Run now'))
  unmount()
  await act(async () => send(Response.json({ id: 'started' })))
  expect(navigate).not.toHaveBeenCalled()
})

it('saves an enabled schedule without triggering the run endpoint', async () => {
  const { user, changes, navigate } = await setup('schedule')
  expect(screen.queryByText('a1b2c3d4e5f6')).toBeNull()
  await user.type(screen.getByLabelText('Schedule name'), 'Daily')
  await user.type(screen.getByLabelText('Cron expression'), '0 2 * * *')
  await user.clear(screen.getByLabelText('Time zone'))
  await user.type(screen.getByLabelText('Time zone'), 'UTC')
  await user.click(screen.getByLabelText('Enabled'))
  await user.click(screen.getByRole('button', { name: 'Save schedule' }))
  await waitFor(() => expect(navigate).toHaveBeenCalledWith('runs', { view: 'schedules' }))
  expect(changes).toEqual([{
    path: '/api/projects/sample/schedules',
    body: { name: 'Daily', cron: '0 2 * * *', timezone: 'UTC', enabled: true, selection },
  }])
})

it('counts one case for multiple variants and applies the budget across authorized targets', async () => {
  const props = page({ action: 'new' })
  props.product.budget.max_cases = 1
  props.product.targets = ['a', 'b', 'c']
  const user = userEvent.setup()
  vi.stubGlobal('fetch', vi.fn(async (path: string) => Response.json(path === '/api/targets'
    ? ['a', 'b', 'c', 'other'].map(id => ({ id, build: '2', runners: ['cargo'] }))
    : {
        revision: 'frozen', suites: [], profiles: [], accepted: {}, bindings: [],
        cases: [
          { id: 'add', variants: [{ id: 'owner' }, { id: 'viewer' }] },
          { id: 'read', variants: [{ id: 'owner' }] },
        ],
      })))
  render(<Setup {...props} />)
  await user.click(await screen.findByText('Select all targets'))
  expect(screen.getByText('3 targets')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Run purpose'), 'merge')
  await user.click(screen.getByLabelText('Select all 3 visible variants'))
  const start = screen.getByRole<HTMLButtonElement>('button', { name: 'Run now' })
  expect(start.disabled).toBe(true)
  expect(screen.getByRole('alert').textContent).toMatch(/exceeds/)
  await user.click(screen.getByLabelText('read/owner'))
  expect(start.disabled).toBe(false)
})

it.each([false, true])('allows manual observations and marks blocked native assignments (mixed hosts %s)', async mixed => {
  const props = page({ action: 'new' })
  props.product.targets = ['operator', 'second']
  const start = vi.fn()
  const user = userEvent.setup()
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/targets')) return Response.json([
      { id: 'operator', build: '1', runners: [] },
      { id: 'second', build: '2', runners: mixed ? ['pytest'] : [] },
    ])
    if (path.endsWith('/tree')) return Response.json({
      revision: 'base', suites: [], accepted: {},
      profiles: [{ id: 'api', runner: 'pytest', targets: [] }],
      bindings: [{ case_id: 'read', variant_id: 'local', revision: 1, profile_id: 'api' }],
      cases: [
        { id: 'read', title: 'Read', revision: 1, variants: [{ id: 'local' }] },
        { id: 'review', title: 'Review', revision: 1, variants: [{ id: 'local' }],
          steps: [{ checks: [{ manual_by: 'Operator' }] }] },
      ],
    })
    start(JSON.parse(String(init.body)))
    return Response.json({ id: 'run' })
  }))
  render(<Setup {...props} />)
  expect(await screen.findByText(mixed ? 'Manual only' : 'All targets are manual only.')).toBeTruthy()
  await user.click(screen.getByLabelText(/operator/))
  expect(screen.getByRole('cell', { name: /Runner unavailable/ }).textContent).toContain('Blocked on operator')
  expect(screen.queryByRole('option', { name: 'pytest' })).toBeNull()
  if (mixed) {
    await user.click(screen.getByLabelText(/second/))
    expect(screen.getByRole('cell', { name: /pytest/ }).textContent).toContain('Blocked on operator')
    await user.click(screen.getByLabelText(/second/))
  }
  await user.selectOptions(screen.getByLabelText('Runner'), 'Manual')
  expect(screen.getByText(/Manual checks due/)).toBeTruthy()
  expect(screen.queryByLabelText('read/local')).toBeNull()
  await user.click(screen.getByLabelText('review/local'))
  await user.selectOptions(screen.getByLabelText('Run purpose'), 'merge')
  await user.click(screen.getByText('Run now'))
  expect(start).toHaveBeenCalledWith(expect.objectContaining({
    expected_source_revision: '', targets: ['operator'], selected: [{ case_id: 'review', variant_id: 'local' }],
  }))
})

it('runs a procedure as one independent selection and never imports source acceptance', async () => {
  const user = userEvent.setup()
  const props = page({ action: 'new' })
  props.product.budget.max_cases = 1
  const start = vi.fn()
  const id = 'journey.sha256.hash'
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/targets')) return Response.json([{ id: 'host', build: '4', runners: ['pytest'] }])
    if (path.endsWith('/tree')) return Response.json({
      revision: 'freeze', profiles: [], bindings: [], suites: [], accepted: { edit: 2, [id]: 3 },
      cases: [{ id: 'edit', revision: 2, title: 'Edit', variants: [{ id: 'owner' }] }],
      journeys: [{ id, revision: 3, title: 'Edit then read', variants: [{ id: 'default' }] }],
      journey_sources: { [id]: 'edit-and-read' }, issues: ['A stale procedure pins a missing case revision.'],
    })
    start(JSON.parse(String(init.body)))
    return Response.json({ id: 'run' })
  }))
  render(<Setup {...props} />)
  expect(await screen.findByText(/stale procedure/)).toBeTruthy()
  await user.click(screen.getByLabelText(/host/))
  await user.selectOptions(screen.getByLabelText('Run purpose'), 'release')
  await user.selectOptions(screen.getByLabelText('Test type'), 'procedures')
  expect(screen.queryByLabelText('edit/owner')).toBeNull()
  expect(screen.queryByText('Accepted')).toBeNull()
  expect(screen.getByText('Linked steps')).toBeTruthy()
  await user.click(screen.getByLabelText(id + '/default'))
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({ object_id: 'edit-and-read', case_id: undefined }))
  await user.click(screen.getByText('Run now'))
  expect(start).toHaveBeenCalledWith(expect.objectContaining({
    base: 'freeze', purpose: 'release', selected: [{ case_id: id, variant_id: 'default' }],
  }))
})

it('saves against the original schedule revision after a refresh observes a pause', async () => {
  const props = page({ action: 'schedule', schedule: 'daily' })
  const original = '2026-12-31T00:00:00.123456Z'
  let updated = original
  const submit = vi.fn()
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (init.method === 'PUT') {
      submit(path)
      return Response.json({ error: 'The schedule changed.' }, { status: 409 })
    }
    if (path.endsWith('/targets')) return Response.json([{ id: 'host', build: '4', runners: ['pytest'] }])
    if (path.endsWith('/tree')) return Response.json({
      revision: 'now', profiles: [], bindings: [], suites: [], journeys: [], accepted: {},
      cases: [{ id: 'edit', revision: 1, title: 'Edit', variants: [{ id: 'owner' }] }],
    })
    return Response.json([{
      id: 'daily', updated_at: updated, cron: '0 2 * * *', timezone: 'UTC',
      enabled: updated === original, name: 'Daily', selection,
    }])
  }))
  const view = render(<Setup {...props} />)
  const name = await screen.findByDisplayValue('Daily')
  await userEvent.type(name, ' check')
  updated = '2026-12-31T00:05:00Z'
  view.rerender(<Setup {...props} refreshKey={1} />)
  const save = screen.getByRole<HTMLButtonElement>('button', { name: 'Save schedule' })
  await waitFor(() => expect(save.disabled).toBe(false))
  await userEvent.click(save)
  await screen.findByText('Back to schedules')
  expect(submit).toHaveBeenCalledWith('/api/projects/sample/schedules/daily?updated_at=' + encodeURIComponent(original))
  expect(props.navigate).not.toHaveBeenCalled()
})

it('keeps a stale procedure visible when opening a saved schedule and requires explicit removal', async () => {
  const props = page({ action: 'schedule', schedule: 'daily' })
  vi.stubGlobal('fetch', vi.fn(async (path: string) => {
    if (path.endsWith('/targets')) return Response.json([{ id: 'host', build: '4', runners: ['pytest'] }])
    if (path.endsWith('/tree')) return Response.json({
      revision: 'now', profiles: [], bindings: [], suites: [], journeys: [], accepted: {},
      cases: [{ id: 'read', revision: 1, title: 'Read', variants: [{ id: 'local' }] }],
      issues: ['Procedure pins an earlier revision.'],
    })
    return Response.json([{
      id: 'daily', cron: '0 2 * * *', timezone: 'UTC', enabled: true, name: 'Daily',
      selection: { ...selection, selected: [{ case_id: 'journey.stale', variant_id: 'default' }] },
    }])
  }))
  render(<Setup {...props} />)
  expect(await screen.findByText(/journey\.stale\/default/)).toBeTruthy()
  expect(screen.getByText(/0 variants · 1 procedure/)).toBeTruthy()
  expect(screen.getByText('0 of 1 variant selected')).toBeTruthy()
  expect(screen.getByText('Procedure pins an earlier revision.')).toBeTruthy()
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save schedule' }).disabled).toBe(true)
  await userEvent.click(screen.getByText('Remove unavailable items'))
  expect(screen.queryByText(/journey\.stale\/default/)).toBeNull()
  expect(screen.queryByText(/0 variants · 1 procedure/)).toBeNull()
})
