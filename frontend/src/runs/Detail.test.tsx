// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { Runs } from './index'
import { page } from './testPage'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const run = {
  id: 'r1', generation: 7, status: 'running', trigger: 'Operator', files: [],
  created_at: '2026-12-31T17:00:00Z', test_revision: 'frozen',
  selection: { purpose: 'merge', targets: ['host'], selected: [{ case_id: 'read', variant_id: 'viewer' }] },
  progress: { total: 3, completed: 1, blocked: 1, active: ['host / read'], cleanup: ['Busy port'] },
}

it('pauses new assignments, resumes and confirms stop with the visible generation', async () => {
  const user = userEvent.setup()
  const actions: unknown[] = []
  let snapshot = run
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/control')) {
      const body = JSON.parse(String(init.body))
      actions.push(body)
      snapshot = { ...snapshot, status: body.action === 'pause' ? 'paused' : 'running', generation: snapshot.generation + 1 }
    }
    return Response.json(snapshot)
  }))
  render(<Runs {...page({ run: 'r1' })} />)
  expect(await screen.findByText('1 of 3 assignments · 1 blocked')).toBeTruthy()
  expect(screen.getByText('Cleanup · Busy port')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Pause' }))
  await user.click(await screen.findByRole('button', { name: 'Resume' }))
  await screen.findByRole('button', { name: 'Pause' })
  vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
  await user.click(screen.getByRole('button', { name: 'Stop' }))
  expect(actions).toHaveLength(2)
  await user.click(screen.getByRole('button', { name: 'Stop' }))
  expect(actions).toEqual([
    { action: 'pause', generation: 7 }, { action: 'resume', generation: 8 }, { action: 'stop', generation: 9 },
  ])
})

it('opens the frozen case and a specific evidence path, retaining earlier attempts when retrying', async () => {
  const user = userEvent.setup()
  const props = page({ run: 'r1', case_id: 'read', variant: 'viewer', target: 'host' })
  const actions: unknown[] = []
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/control')) actions.push(JSON.parse(String(init.body)))
    return Response.json({
      ...run, status: 'completed',
      result: {
        issues: [], unknown: ['unmapped-test'], elapsed_ms: 5, runner_ms: 4,
        results: [{
          case_id: 'read', variant_id: 'viewer', revision: 4, target: 'host', outcome: 'failed', reason: 'Bad name',
          attempts: [{ attempt: 1, started: true, outcome: 'failed', checks: [], evidence: ['logs/1#2.txt'] }],
        }],
      },
    })
  }))
  render(<Runs {...props} />)
  expect(await screen.findByText('First failure')).toBeTruthy()
  expect(screen.getByText('Unmatched results · unmapped-test')).toBeTruthy()
  expect(screen.getByRole('link', { name: /1#2/ }).getAttribute('href')).toBe('/api/projects/sample/runs/r1/file?path=logs%2F1%232.txt')
  await user.click(screen.getByRole('button', { name: 'Open case revision 4' }))
  expect(props.navigate).toHaveBeenCalledWith('suites', { case_id: 'read', revision: 'frozen', variant: 'viewer' })
  await user.click(screen.getByRole('button', { name: 'Retry eligible work' }))
  await waitFor(() => expect(actions).toEqual([{ action: 'retry', generation: 7 }]))
  expect(screen.getByText('First failure')).toBeTruthy()
})
