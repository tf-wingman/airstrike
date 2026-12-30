// @vitest-environment jsdom
import { useState } from 'react'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { Agent, Step, Task } from '../../generated'
import { newStep, newTask } from './declarations'
import { TaskFields } from './TaskFields'

vi.mock('../../workspace', () => ({ useWorkspace: () => ({ bindings: [] }) }))
afterEach(cleanup)

function Setup({
  initial,
  agents = [],
  sources,
}: {
  initial: Task
  agents?: Agent[]
  sources?: Step[]
}) {
  const [task, change] = useState(initial)
  return (
    <form aria-label="Task editor">
      <TaskFields task={task} agents={agents} sources={sources} onChange={change} />
      <output>{JSON.stringify(task)}</output>
    </form>
  )
}
const current = () => JSON.parse(screen.getByRole('status').textContent!)
const valid = () => (screen.getByRole('form') as HTMLFormElement).checkValidity()

it('builds browser actions with accessible selectors, screenshots and optional global key presses', async () => {
  const user = userEvent.setup()
  render(<Setup initial={newTask('command')} />)
  await user.selectOptions(screen.getByLabelText('Task'), 'browser')
  await user.type(screen.getByLabelText('URL'), 'https://example.org/')
  await user.click(screen.getByText('Add browser operation'))
  await user.selectOptions(screen.getByLabelText('Operation 1'), 'click')
  await user.selectOptions(screen.getByLabelText('Locator'), 'role')
  await user.type(screen.getByLabelText('Selector'), 'button')
  await user.type(screen.getByLabelText('Accessible name'), 'Save')
  await user.click(screen.getByText('Capture screenshot'))
  await user.click(screen.getByText('Add browser operation'))
  await user.selectOptions(screen.getByLabelText('Operation 2'), 'press')
  await user.type(screen.getByLabelText('Key to press'), 'Enter')
  expect(current()).toEqual({
    kind: 'browser',
    url: 'https://example.org/',
    screenshot: true,
    steps: [
      { op: 'click', selector: { role: 'button', name: 'Save' } },
      { op: 'press', key: 'Enter' },
    ],
  })
  expect(valid()).toBe(true)
})

it('preserves existing operation metadata while changing fields', async () => {
  const user = userEvent.setup()
  const step = { op: 'visible', selector: { text: 'Confirm' }, nth: 0, id: 'one', timeout_ms: 4000 }
  render(
    <Setup
      initial={{ kind: 'browser', url: 'https://example.org', screenshot: false, steps: [step] }}
    />,
  )
  await user.selectOptions(screen.getByLabelText('Operation 1'), 'click')
  expect(current().steps).toEqual([{ ...step, op: 'click' }])
  await user.click(screen.getByLabelText('Remove operation 1'))
  expect(current().steps).toEqual([])
})

it('prevents an HTTP body left over from a previous write method', async () => {
  const user = userEvent.setup()
  render(
    <Setup
      initial={{ kind: 'http', url: 'https://example.org', body: 'request', method: 'POST' }}
    />,
  )
  expect(valid()).toBe(true)
  await user.selectOptions(screen.getByLabelText('Method'), 'HEAD')
  expect(valid()).toBe(false)
  await user.clear(screen.getByLabelText('Request body'))
  expect(valid()).toBe(true)
})

it('requires a driver, goal and rationale before using an agent', async () => {
  const user = userEvent.setup()
  render(
    <Setup
      initial={newTask('agent')}
      agents={[
        { key: 'drive', role: 'test_driver', name: 'Driver' } as Agent,
        { key: 'judge', role: 'judge', name: 'Judge' } as Agent,
      ]}
    />,
  )
  expect(screen.queryByRole('option', { name: 'Judge' })).toBeNull()
  await user.selectOptions(screen.getByLabelText('Test driver'), 'drive')
  await user.type(screen.getByLabelText('Goal'), 'Ask for help')
  expect(valid()).toBe(false)
  await user.type(screen.getByLabelText('Why use an agent?'), 'Adapt to ambiguous replies')
  expect(valid()).toBe(true)
})

it('offers prerequisite outputs for goals and browser fills, keeping assertions independent', async () => {
  const user = userEvent.setup()
  const source = { ...newStep([]), task: newTask('agent') }
  render(<Setup initial={newTask('agent')} sources={[source]} />)
  await user.type(screen.getByLabelText('Goal'), 'Review ')
  await user.selectOptions(screen.getByLabelText('Insert step output into Goal'), 'step-1')
  expect(current().goal).toEqual('Review {{step:step-1.stdout}}')
  await user.selectOptions(screen.getByLabelText('Task'), 'browser')
  await user.click(screen.getByText('Add browser operation'))
  await user.selectOptions(screen.getByLabelText('Operation 1'), 'text')
  expect(screen.queryByLabelText(/Insert step output/)).toBeNull()
  await user.selectOptions(screen.getByLabelText('Operation 1'), 'fill')
  await user.selectOptions(screen.getByLabelText('Insert step output into Value'), 'step-1')
  expect(current().steps[0].value).toEqual('{{step:step-1.stdout}}')
})

it('edits the matching route in a large list without changing hidden routes', async () => {
  const user = userEvent.setup()
  const dimensions = [
    { key: 'os', name: 'OS', values: ['Linux', 'macOS'] },
    { key: 'fs', name: 'Format', values: Array.from({ length: 62 }, (_, i) => 'fmt-' + i) },
  ]
  const routes = dimensions[1].values.map((format, i) => ({
    command: 'read-' + i,
    when: { fs: [format] },
  }))
  function SetupRoutes() {
    const [task, set] = useState<Task>({ kind: 'command_map', routes })
    return (
      <form>
        <TaskFields task={task} agents={[]} dimensions={dimensions} onChange={set} />
        <output>{JSON.stringify(task)}</output>
      </form>
    )
  }
  render(<SetupRoutes />)
  expect(screen.getAllByRole('button', { name: /Edit route/ })).toHaveLength(6)
  expect(screen.queryByLabelText('Command')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Next routes' }))
  expect(screen.getByText('read-6')).toBeTruthy()
  await user.type(screen.getByLabelText('Filter routes'), 'FMT-61  read')
  expect(screen.getAllByRole('button', { name: /Edit route/ })).toHaveLength(1)
  await user.click(screen.getByRole('button', { name: 'Edit route 62' }))
  await user.type(screen.getByLabelText('Command'), '-new')
  await user.selectOptions(screen.getByLabelText('Route parameter'), 'os')
  await user.click(screen.getByLabelText('Linux'))
  await user.click(screen.getByRole('button', { name: 'Done editing route' }))
  expect(screen.getByText('read-61-new')).toBeTruthy()
  expect(current().routes).toEqual([
    ...routes.slice(0, 61),
    { command: 'read-61-new', when: { os: ['Linux'], fs: ['fmt-61'] } },
  ])
})
