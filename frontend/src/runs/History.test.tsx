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

it('shows the original trigger, gaps and available run files separately from run completion', async () => {
  const props = page()
  vi.stubGlobal('fetch', vi.fn(async () => Response.json([{
    id: 'r1', generation: 1, status: 'completed', created_at: '2026-12-31T12:00:00Z', trigger: 'Schedule Daily',
    selection: { purpose: 'release', targets: ['host'] },
    counts: { selected: 3, passed: 1, failed: 2, attempts: 4, required_gaps: 2 },
    files: ['summary.md', 'summary.html', 'report.md', 'report.html', 'log.md'], unavailable: ['log.md'],
  }])))
  render(<History {...props} />)
  expect(await screen.findByText('Schedule Daily')).toBeTruthy()
  expect(screen.getByText('4 attempts · 2 required gaps')).toBeTruthy()
  expect(screen.getByText('log.md unavailable')).toBeTruthy()
  expect(screen.getByRole('link', { name: 'Report HTML' }).getAttribute('href')).toBe('/api/projects/sample/runs/r1/files/report.html')
  expect(screen.getByRole('link', { name: 'Summary Markdown' }).hasAttribute('download')).toBe(true)
  await userEvent.click(screen.getByRole('button', { name: 'Release · r1' }))
  expect(props.navigate).toHaveBeenCalledWith('runs', { run: 'r1' })
})
