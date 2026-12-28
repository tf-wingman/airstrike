// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { CaseEditor } from './CaseEditor'
import { preparedRun } from './__tests__/run'
import { newCase } from './declarations'

const { definition } = preparedRun().plan
const workspace = {
  snapshot: { definition },
  canWrite: true,
  revision: 4,
  bindings: [],
  saveDefinition: vi.fn(),
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('authors prerequisite steps, executable tasks and scoped resource requirements', async () => {
  const user = userEvent.setup()
  render(
    <CaseEditor
      creating
      value={newCase(definition.behaviors[0])}
      onSaved={vi.fn()}
      onClose={vi.fn()}
    />,
  )
  await user.type(screen.getByLabelText('Name'), 'Read twice')
  await user.type(screen.getByLabelText('Command'), 'read')
  await user.click(screen.getByRole('button', { name: 'Add step' }))
  await user.type(screen.getByLabelText('Command'), 'inspect')
  await user.click(screen.getByLabelText('step-1'))
  expect((screen.getByLabelText('Move step earlier') as HTMLButtonElement).disabled).toBe(true)
  await user.selectOptions(screen.getByLabelText('Editing step'), '0')
  expect((screen.getByLabelText('Remove step') as HTMLButtonElement).disabled).toBe(true)
  await user.click(screen.getByText('Configuration and prerequisites'))
  await user.click(screen.getByLabelText('safe'))
  await user.click(screen.getByText('Hosts and resources'))
  await user.click(screen.getByRole('button', { name: 'Add claim' }))
  await user.type(screen.getByLabelText('Resource claims key 1'), 'disk')
  await user.click(screen.getByRole('button', { name: 'Add test case' }))
  expect(workspace.saveDefinition).toHaveBeenCalledWith(
    {
      ...definition,
      cases: [
        ...definition.cases,
        expect.objectContaining({
          key: 'read-twice',
          when: { mode: ['safe'] },
          claims: { disk: 1 },
          steps: [
            expect.objectContaining({
              key: 'step-1',
              action: 'read',
              behaviors: ['denied'],
              task: { kind: 'command', command: 'read' },
            }),
            expect.objectContaining({
              key: 'step-2',
              action: 'read',
              requires: ['step-1'],
              task: { kind: 'command', command: 'inspect' },
            }),
          ],
        }),
      ],
    },
    'Add test case read-twice',
    4,
  )
})

it('prevents switching away from an invalid task and rejects unsupported task shapes', async () => {
  const user = userEvent.setup()
  render(<CaseEditor creating value={newCase()} onSaved={vi.fn()} onClose={vi.fn()} />)
  await user.click(screen.getByRole('button', { name: 'Add step' }))
  expect((screen.getByLabelText('Editing step') as HTMLSelectElement).options.length).toBe(1)
  await user.click(screen.getByRole('button', { name: 'JSON' }))
  const value = newCase()
  const step = value.steps[0]
  fireEvent.change(screen.getByLabelText('Test case JSON'), {
    target: {
      value: JSON.stringify({ ...value, steps: [{ ...step, task: { kind: 'invalid' } }] }),
    },
  })
  await user.click(screen.getByRole('button', { name: 'Form' }))
  expect(screen.getByRole('alert').textContent).toContain('Check the JSON')
})
