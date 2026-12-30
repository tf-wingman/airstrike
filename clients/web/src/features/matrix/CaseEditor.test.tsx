// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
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
  expect((screen.getByLabelText('Operation') as HTMLSelectElement).value).toBe('read')
  expect(screen.getByText('Assertions')).toBeTruthy()
  await user.type(screen.getByLabelText('Name'), 'Read twice')
  await user.type(screen.getByLabelText('Command'), 'read')
  await user.click(screen.getByRole('button', { name: 'Add step' }))
  await user.type(screen.getByLabelText('Command'), 'inspect')
  await user.click(screen.getByLabelText('step-1'))
  expect((screen.getByLabelText('Move step earlier') as HTMLButtonElement).disabled).toBe(true)
  await user.selectOptions(screen.getByLabelText('Editing step'), '0')
  expect((screen.getByLabelText('Remove step') as HTMLButtonElement).disabled).toBe(true)
  await user.click(screen.getByText('Configuration and prerequisites'))
  expect(screen.getByText('{{mode}}')).toBeTruthy()
  await user.click(screen.getByLabelText('safe'))
  await user.click(screen.getByText('Hosts and resources'))
  await user.click(screen.getByRole('button', { name: 'Add capability' }))
  await user.type(screen.getByLabelText('Required capabilities key 1'), 'platform')
  await user.type(screen.getByLabelText('Required capabilities value 1'), 'linux')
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
          labels: { platform: 'linux' },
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

it('inserts only an explicit earlier output in an HTTP JSON value, never its field name', async () => {
  const user = userEvent.setup()
  const draft = newCase(definition.behaviors[0])
  draft.name = 'Review reply'
  draft.key = 'review'
  const response = draft.steps[0]
  response.task = { kind: 'http', method: 'GET', url: 'https://example.org/', body: '' }
  draft.steps.push({
    ...response,
    key: 'step-2',
    task: {
      kind: 'http',
      method: 'POST',
      url: 'https://example.org/review',
      body: '{"text":"reply"}',
    },
  })
  render(<CaseEditor creating value={draft} onSaved={vi.fn()} onClose={vi.fn()} />)
  await user.selectOptions(screen.getByLabelText('Editing step'), '1')
  expect(screen.queryByLabelText('Insert step output into Request body')).toBeNull()
  await user.click(screen.getByLabelText('step-1'))
  const field = screen.getByLabelText('Request body') as HTMLTextAreaElement
  const picker = screen.getByLabelText('Insert step output into Request body')
  field.setSelectionRange(2, 6)
  await user.selectOptions(picker, 'step-1')
  expect(screen.getByRole('alert').textContent).toContain('quoted JSON value')
  expect(field.value).toBe('{"text":"reply"}')
  field.setSelectionRange(9, 14)
  await user.selectOptions(picker, 'step-1')
  expect(field.value).toBe('{"text":"{{step:step-1.stdout}}"}')
  await user.click(screen.getByRole('button', { name: 'Add test case' }))
  expect(workspace.saveDefinition.mock.calls[0][0].cases.at(-1).steps[1]).toMatchObject({
    requires: ['step-1'],
    task: { body: field.value },
  })
})

it('keeps a bound command while adding configuration conditions and restores the map from JSON', async () => {
  const user = userEvent.setup()
  const draft = newCase(definition.behaviors[0])
  draft.name = 'Read by mode'
  draft.key = 'read-mode'
  draft.steps[0].task = { kind: 'command', command: 'read-safe' }
  render(<CaseEditor creating value={draft} onSaved={vi.fn()} onClose={vi.fn()} />)
  await user.selectOptions(screen.getByLabelText('Task'), 'Command by configuration')
  const routes = within(screen.getByRole('region', { name: 'Command routes' }))
  expect((screen.getByLabelText('Command') as HTMLInputElement).value).toBe('read-safe')
  await user.click(screen.getByRole('button', { name: 'Done editing route' }))
  await user.click(screen.getByRole('button', { name: 'Add test case' }))
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await user.click(routes.getByRole('checkbox', { name: 'safe' }))
  await user.click(screen.getByRole('button', { name: 'Done editing route' }))
  await user.click(screen.getByRole('button', { name: 'Add route' }))
  await user.type(screen.getByLabelText('Command'), 'bad argument')
  await user.click(routes.getByRole('checkbox', { name: 'safe' }))
  await user.click(screen.getByRole('button', { name: 'Done editing route' }))
  expect(screen.getByText('Route 2 of 2')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Remove route' }))
  await user.click(screen.getByRole('button', { name: 'JSON' }))
  await user.click(screen.getByRole('button', { name: 'Form' }))
  expect(screen.getByText('read-safe')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Add test case' }))
  expect(workspace.saveDefinition.mock.calls[0][0].cases.at(-1).steps[0].task).toEqual({
    kind: 'command_map',
    routes: [{ command: 'read-safe', when: { mode: ['safe'] } }],
  })
})

it('guards route inputs when returning from JSON', async () => {
  const user = userEvent.setup()
  const draft = newCase(definition.behaviors[0])
  render(<CaseEditor creating value={draft} onSaved={vi.fn()} onClose={vi.fn()} />)
  await user.click(screen.getByRole('button', { name: 'JSON' }))
  for (const routes of [[], [null], [{ command: 'read', when: { mode: 'safe' } }]]) {
    const task = { kind: 'command_map', routes }
    fireEvent.change(screen.getByLabelText('Test case JSON'), {
      target: { value: JSON.stringify({ ...draft, steps: [{ ...draft.steps[0], task }] }) },
    })
    await user.click(screen.getByRole('button', { name: 'Form' }))
    expect(screen.getByRole('alert').textContent).toContain('Check the JSON')
  }
})
