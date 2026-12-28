// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { preparedRun } from './__tests__/run'
import { attachResults } from './projection'
import { Inspector } from './Inspector'

const workspace = { canWrite: true, navigate: vi.fn(), ask: vi.fn() }
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('links frozen evidence to its case and job without sending anything to chat', async () => {
  const user = userEvent.setup()
  const run = preparedRun()
  const { plan, assessment } = run
  assessment.checks[0].actual = '\x1b[33m<img src=x>'
  render(
    <Inspector
      run={run}
      plan={plan}
      selection={{ behavior: 'denied' }}
      facts={attachResults(plan.obligations, assessment.cells)}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('Pass · Verified refusal')).toBeTruthy()
  expect(screen.getByText('exit_code equals 1')).toBeTruthy()
  expect(screen.getByText('\\x1b[33m<img src=x>')).toBeTruthy()
  expect(screen.queryByRole('img')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Edit behavior' })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Private resource' }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'private', 'record')
  await user.click(screen.getByRole('button', { name: 'View logs' }))
  expect(workspace.navigate).toHaveBeenCalledWith('runs', 'record', 'job')
  expect(workspace.ask).not.toHaveBeenCalled()
})

it('starts a case for the exact missing obligation without selecting other configurations', async () => {
  const user = userEvent.setup()
  const { plan } = preparedRun()
  plan.obligations[0].disposition = 'missing'
  plan.obligations[0].reason = 'No case maps to this behavior'
  plan.assignments = []
  render(
    <Inspector
      plan={plan}
      selection={{ action: 'read' }}
      facts={plan.obligations}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('No case maps to this behavior')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Add test case' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'cases',
    '~new',
    JSON.stringify({ behavior: 'denied', configuration: { mode: 'safe' } }),
  )
})
