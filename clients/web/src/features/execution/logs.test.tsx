// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import type { LogEntry } from '../../generated'
import { saveFile } from './download'
import { LogViewer } from './logs'

vi.mock('./download', () => ({ saveFile: vi.fn() }))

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

it('exports only filtered inert log entries with their original scope and timestamps', async () => {
  const read = vi.fn().mockResolvedValue({
    entries: [
      entry,
      { ...entry, sequence: 3, message: 'selected \x1b[2J[redacted]', internal: 'other' },
    ],
    next: 3,
    more: false,
  })
  render(<LogViewer read={read} live={false} />)
  await screen.findByText(entry.message)
  fireEvent.change(screen.getByLabelText('Search log messages'), { target: { value: 'selected' } })
  fireEvent.click(screen.getByRole('button', { name: 'Save visible logs' }))
  const [[blob, name]] = vi.mocked(saveFile).mock.calls
  expect(name).toBe('airstrike-logs-run-3.json')
  const reader = new FileReader()
  const body = new Promise<string>((resolve) => {
    reader.onload = () => resolve(String(reader.result))
    reader.readAsText(blob)
  })
  expect(JSON.parse(await body)).toEqual([
    { ...entry, sequence: 3, message: 'selected \\x1b[2J[redacted]' },
  ])
  expect(read).toHaveBeenCalledOnce()
})

it('seeks across setup pages to the requested step and can search back to an earlier phase', async () => {
  const entries = Array.from({ length: 401 }, (_, index) => ({
    ...entry,
    sequence: index + 1,
    step_key: index === 400 ? 'launch' : index < 200 ? '_build' : '_fixture',
    message: index === 400 ? 'ready' : 'setup ' + index,
  }))
  const read = vi.fn(async (after: number, limit: number) => ({
    entries: entries.slice(after, after + limit),
    next: Math.min(entries.length, after + limit),
    more: entries.length > after + limit,
  }))
  render(<LogViewer read={read} live={false} initialStep="launch" />)
  await screen.findByText('ready')
  expect(read.mock.calls.map(([after]) => after)).toEqual([0, 200, 400])
  fireEvent.change(screen.getByLabelText('Step'), { target: { value: '' } })
  fireEvent.change(screen.getByLabelText('Search log messages'), { target: { value: 'setup 101' } })
  fireEvent.click(screen.getByRole('button', { name: 'Earlier matches' }))
  await screen.findByText('setup 101')
  expect(read.mock.calls.map(([after]) => after)).toEqual([0, 200, 400, 200, 0])
  expect(screen.getByRole('option', { name: 'Build' })).toBeTruthy()
  fireEvent.change(screen.getByLabelText('Phase'), { target: { value: 'Build' } })
  expect(screen.getByText('setup 101')).toBeTruthy()
})
