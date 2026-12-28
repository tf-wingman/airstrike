// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import type { LogEntry } from '../../generated'
import { LogViewer } from './logs'

const entry: LogEntry = {
  sequence: 1,
  run_id: 'run',
  job_id: 'job',
  attempt_id: 'attempt',
  source: 'worker',
  level: 'info',
  message: 'Workspace prepared',
  step_key: 'prepare',
  observed_at: '2026-01-07T12:30:00Z',
}

afterEach(cleanup)

it('opens the selected step and combines filters on archived output', async () => {
  const read = vi.fn().mockResolvedValue({
    entries: [
      entry,
      {
        ...entry,
        sequence: 3,
        step_key: 'launch',
        source: 'stderr',
        level: 'error',
        message: 'missing [1]',
      },
      { ...entry, sequence: 4, step_key: 'launch', message: 'closed' },
    ],
    next: 4,
    more: false,
  })
  render(<LogViewer read={read} live={false} initialStep="launch" />)
  await screen.findByText('closed')
  expect(screen.queryByText(entry.message)).toBeNull()
  fireEvent.change(screen.getByLabelText('Source'), { target: { value: 'stderr' } })
  expect(screen.queryByText('closed')).toBeNull()
  fireEvent.change(screen.getByLabelText('Search log messages'), { target: { value: '[1]' } })
  expect(screen.getByText('[1]').tagName).toBe('MARK')
  fireEvent.change(screen.getByLabelText('Severity'), { target: { value: 'info' } })
  expect(screen.getByText('No matching entries on this page.')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Clear all' }))
  expect(screen.getByText(entry.message)).toBeTruthy()
  expect(read).toHaveBeenCalledOnce()
})

it('preserves the reading position when live follow is paused', async () => {
  const read = vi.fn().mockResolvedValue({ entries: [entry], next: 1, more: false })
  render(<LogViewer read={read} live />)
  await screen.findByText(entry.message)
  const output = screen.getByRole('region', { name: 'Log output' })
  output.scrollTop = 54
  fireEvent.click(screen.getByRole('button', { name: 'Pause follow' }))
  expect(output.scrollTop).toBe(54)
  expect(screen.getByRole('button', { name: 'Follow live' })).toBeTruthy()
})
