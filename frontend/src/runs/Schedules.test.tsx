// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { Schedules } from './Schedules'
import { page } from './testPage'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('renders selected test IDs only on demand and keeps every page accessible', async () => {
  const selected = Array.from({ length: 601 }, (_, i) => ({ case_id: 'case-' + i, variant_id: 'reader' }))
  vi.stubGlobal('fetch', vi.fn(async () => Response.json([{
    id: 'all', name: 'Daily', timezone: 'UTC', enabled: false,
    selection: { purpose: 'broader', selected, targets: ['host'] },
  }])))
  const user = userEvent.setup()
  render(<Schedules {...page()} />)
  const summary = await screen.findByText('601 cases · 601 case variants')
  expect(screen.queryByText('case-0/reader')).toBeNull()
  await user.click(summary)
  expect(await screen.findByText('case-0/reader')).toBeTruthy()
  expect(screen.getAllByRole('listitem')).toHaveLength(30)
  await user.click(screen.getByRole('button', { name: 'Next selected tests' }))
  expect(screen.getByText('case-30/reader')).toBeTruthy()
})

it('preserves the exact selection on pause, opens the correct editor and confirms deletion', async () => {
  const user = userEvent.setup()
  const props = page()
  const input = {
    name: 'Daily', cron: '0 2 * * *', timezone: 'Asia/Tokyo', enabled: true,
    selection: { purpose: 'broader', selected: [{ case_id: 'read', variant_id: 'guest' }], targets: ['host'] },
  }
  let item = input
  const changes: string[] = []
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (init.method === 'GET') return Response.json(changes.includes('DELETE') ? [] : [{
      ...item, id: 'daily', next_run: item.enabled ? '2026-12-31T17:00:00Z' : null, last_error: '',
      updated_at: item.enabled ? '2026-12-30T00:01:00.123456Z' : '2026-12-30T00:02:00Z',
    }])
    const expected = init.method === 'PUT' ? '2026-12-30T00:01:00.123456Z' : '2026-12-30T00:02:00Z'
    expect(path).toBe('/api/projects/sample/schedules/daily?updated_at=' + encodeURIComponent(expected))
    changes.push(String(init.method))
    if (init.method === 'PUT') item = JSON.parse(String(init.body))
    return Response.json({})
  }))
  render(<Schedules {...props} />)
  expect(await screen.findByTitle('2026-12-31T17:00:00Z')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Pause' }))
  await screen.findByRole('button', { name: 'Enable' })
  expect(item).toEqual({ ...input, enabled: false })
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  expect(props.navigate).toHaveBeenCalledWith('runs', { action: 'schedule', schedule: 'daily' })
  vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
  const remove = screen.getByRole('button', { name: 'Delete' })
  await user.click(remove)
  expect(changes).toEqual(['PUT'])
  await user.click(remove)
  expect(await screen.findByText('No schedules')).toBeTruthy()
  expect(changes).toEqual(['PUT', 'DELETE'])
})
