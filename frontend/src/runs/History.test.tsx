// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { History } from './History'
import { page } from './testPage'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('separates an empty plan from full evidence for known obligations', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json([0, 8].map(total => ({
    id: `sample-${total}`, generation: 1, status: 'completed', created_at: '2026-12-31T12:00:00Z',
    selection: { purpose: 'release', targets: ['host'] }, files: [], unavailable: [],
    counts: { attempts: 8, required_gaps: 0, required_obligations: total },
  })))))
  render(<History {...page()} />)
  expect(await screen.findByText(/No required obligations recorded/)).toBeTruthy()
  expect(screen.getByText(/Required evidence gaps · 0 of 8/)).toBeTruthy()
})

it('shows the original trigger, gaps and available run files separately from run completion', async () => {
  const props = page()
  const id = '019b6f40-32ba-7365-80db-21dfeb380f02'
  vi.stubGlobal('fetch', vi.fn(async () => Response.json([{
    id, generation: 1, status: 'completed', created_at: '2026-12-31T12:00:00Z', trigger: 'Schedule Daily',
    selection: { purpose: 'release', targets: ['host'] },
    counts: { selected: 3, passed: 1, failed: 2, attempts: 4, required_gaps: 2 },
    files: ['summary.md', 'summary.html', 'report.md', 'report.html', 'log.md'], unavailable: ['log.md'],
  }])))
  render(<History {...props} />)
  expect(await screen.findByText('Schedule Daily')).toBeTruthy()
  expect(screen.getByText('4 attempts · 2 required gaps')).toBeTruthy()
  expect(screen.getByText('log.md unavailable')).toBeTruthy()
  expect(screen.getByRole('link', { name: 'Report HTML' }).getAttribute('href')).toBe('/api/projects/sample/runs/' + id + '/files/report.html')
  expect(screen.getByRole('link', { name: 'Summary Markdown' }).hasAttribute('download')).toBe(true)
  const open = screen.getByRole('button', { name: 'Release · eb380f02' })
  expect(open.title).toBe(id)
  await userEvent.click(open)
  expect(props.navigate).toHaveBeenCalledWith('runs', { run: id })
})
