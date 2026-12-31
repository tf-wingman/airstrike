// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { ContextLabel, Exchange } from './Exchange'
import type { Turn } from './useConversation'

afterEach(cleanup)

it('distinguishes nearby runs by suffix while keeping the Git revision prefix', () => {
  const runs = ['019535ab-d15b-7073-8acb-1c24c09a832f', '019535ab-d15c-71fe-8752-79feee68a811']
  render(<>{runs.map(run => <ContextLabel key={run} product="Documents" page="runs"
    context={{run, revision: 'abc123de4567'}} />)}</>)
  expect(screen.getByText('Runs · c09a832f · abc123de')).toBeTruthy()
  expect(screen.getByText('Runs · ee68a811 · abc123de')).toBeTruthy()
  for (const run of runs) expect(screen.getByText(run)).toBeTruthy()
})

function props(status: Turn['status']) {
  const turn: Turn = {
    id: 'request', message: 'Remove the name.', page: 'suites', status, created_at: '',
    context: {
      suite: 'documents', case_id: 'rename', revision: 'base', variant: 'viewer',
      check_id: 'name', focused_field: 'expected', filters: {role: 'viewer'},
    },
    reply: 'This removes a required value.', path: 'cases/rename.json', revision: 'base',
    changes: [{field: '/variants/viewer/expected/name', before: null, after: {$absent: true}}],
  }
  return {turn, navigate: vi.fn(), control: vi.fn(), dirty: false, busy: false, product: 'Documents'}
}

it('distinguishes removed fields from null and requires the requested decision', async () => {
  const selection = props('confirmation')
  const user = userEvent.setup()
  const {rerender} = render(<Exchange {...selection} />)
  expect(screen.getByText('null').className).toBe('syntax-constant')
  expect(screen.getByText('Absent')).toBeTruthy()
  await user.click(screen.getByRole('button', {name: 'Confirm change'}))
  expect(selection.control).toHaveBeenCalledWith(selection.turn, 'confirm')
  rerender(<Exchange {...selection} dirty />)
  await user.click(screen.getByRole('button', {name: 'Confirm change'}))
  expect(selection.control).toHaveBeenCalledOnce()
  await user.click(screen.getByRole('button', {name: 'Cancel'}))
  expect(selection.control).toHaveBeenLastCalledWith(selection.turn, 'cancel')
})

it('opens a saved change at the returned revision and retains its original context', async () => {
  const selection = props('applied')
  selection.turn.revision = 'new-revision'
  const user = userEvent.setup()
  render(<Exchange {...selection} />)
  expect(screen.getByText('Draft saved')).toBeTruthy()
  await user.click(screen.getByText(/Suites · rename · viewer · name · base/))
  expect(screen.getByText('Filter · role')).toBeTruthy()
  await user.click(screen.getByRole('button', {name: /Case rename/}))
  expect(selection.navigate).toHaveBeenCalledWith('suites', {
    suite: 'documents', case_id: 'rename', variant: 'viewer', revision: 'new-revision',
  })
})

it('shows a conflict without granting the reply any UI actions', () => {
  const selection = props('conflict')
  selection.turn.reply = '<button>Start run</button>'
  selection.turn.path = 'reports/private.html'
  render(<Exchange {...selection} />)
  expect(screen.getByText(/change not saved/)).toBeTruthy()
  expect(screen.getByText('<button>Start run</button>')).toBeTruthy()
  expect(screen.queryByRole('button')).toBeNull()
})
