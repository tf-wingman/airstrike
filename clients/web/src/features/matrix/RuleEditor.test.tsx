// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Definition } from '../../generated'
import { blankEntries, newBehavior } from './declarations'
import { RuleEditor, type RuleEdit } from './RuleEditor'

const action = { ...blankEntries.actions, key: 'read', name: 'Read' }
const definition: Definition = {
  actions: [action],
  behaviors: [{ ...newBehavior('read'), key: 'found', name: 'File found' }],
  dimensions: [{ key: 'os', name: 'System', values: ['mac', 'linux'] }],
  agents: [],
  programs: [],
  campaigns: [],
  resources: [],
  hosts: [],
  cases: [],
  exclusions: [],
}
const workspace = { revision: 3, snapshot: { definition }, canWrite: true, saveDefinition: vi.fn() }
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
beforeEach(() => {
  workspace.revision = 3
  workspace.saveDefinition.mockReset()
})
afterEach(cleanup)

const open = (request: RuleEdit) => (
  <RuleEditor request={request} onClose={vi.fn()} onSaved={vi.fn()} />
)

describe('matrix editor', () => {
  it('explains when a direct edit resets the origin and respects an explicit change', async () => {
    const user = userEvent.setup()
    render(open({ section: 'actions', value: { ...action, origin: 'inferred' } }))
    expect(screen.getByText(/Inferred operation. Saving edits/)).toBeTruthy()
    await user.selectOptions(screen.getByLabelText('Origin'), 'approved')
    expect(screen.queryByText(/Saving edits/)).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    expect(workspace.saveDefinition.mock.calls[0][0].actions[0].origin).toBe('approved')
  })

  it.each(['inferred', 'approved'] as const)(
    'explains how direct edits affect the %s parameter',
    async (origin) => {
      const user = userEvent.setup()
      const dimension = { ...definition.dimensions[0], origin }
      render(open({ section: 'dimensions', value: dimension }))
      expect(
        screen.getByText(/parameter\. Editing it here changes its origin to Manual/),
      ).toBeTruthy()
      expect(screen.queryByLabelText('Source')).toBeNull()
      expect(screen.queryByLabelText('Origin')).toBeNull()
      await user.click(screen.getByRole('button', { name: 'JSON' }))
      expect(
        JSON.parse((screen.getByLabelText('Parameter JSON') as HTMLTextAreaElement).value),
      ).toEqual(dimension)
      const edit = screen.getByLabelText('Parameter JSON')
      fireEvent.change(edit, {
        target: { value: JSON.stringify({ ...dimension, origin: 'manual' }) },
      })
      await user.click(screen.getByRole('button', { name: 'Form' }))
      expect(screen.getByRole('alert').textContent).toContain('Keep the parameter origin unchanged')
      fireEvent.change(edit, { target: { value: JSON.stringify(definition.dimensions[0]) } })
      await user.click(screen.getByRole('button', { name: 'Form' }))
      await user.click(screen.getByRole('button', { name: 'Save changes' }))
      expect(workspace.saveDefinition.mock.calls[0][0].dimensions).toEqual([dimension])
    },
  )

  it('explains the limits of completion checks and the critical threshold', async () => {
    const user = userEvent.setup()
    render(open({ section: 'behaviors', value: newBehavior('read'), creating: true }))
    await user.selectOptions(screen.getByLabelText('Observe'), 'status')
    expect(
      screen.getByText(/Completed observations can include failed browser assertions/),
    ).toBeTruthy()
    await user.click(screen.getByLabelText('Critical expected behavior'))
    expect(screen.getByText(/Every trial must satisfy/)).toBeTruthy()
    await user.selectOptions(screen.getByLabelText('Observe'), 'exit_code')
    expect(screen.queryByText(/Completed observations/)).toBeNull()
    expect((screen.getByLabelText('Expected value') as HTMLTextAreaElement).value).toBe('0')
  })
  it('saves a scoped observable expectation against its captured definition', async () => {
    const user = userEvent.setup()
    render(open({ section: 'behaviors', value: newBehavior('read'), creating: true }))
    await user.type(screen.getByLabelText('Name'), 'Refuse access')
    await user.selectOptions(screen.getByLabelText('Expectation'), 'refuse')
    await user.selectOptions(screen.getByLabelText('Observe'), 'http_status')
    const expected = screen.getByLabelText('Expected value')
    await user.clear(expected)
    await user.type(expected, '403')
    await user.click(screen.getByLabelText('linux'))
    await user.click(screen.getByRole('button', { name: 'Add expected behavior' }))
    expect(workspace.saveDefinition).toHaveBeenCalledWith(
      {
        ...definition,
        behaviors: [
          ...definition.behaviors,
          expect.objectContaining({
            key: 'refuse-access',
            name: 'Refuse access',
            action: 'read',
            expectation: 'refuse',
            when: { os: ['linux'] },
            check: expect.objectContaining({
              field: 'http_status',
              comparison: 'equals',
              value: '403',
            }),
          }),
        ],
      },
      'Add expected behavior refuse-access',
      3,
    )
  })
  it('rejects invalid JSON before returning to a form and preserves the draft on conflicts', async () => {
    const user = userEvent.setup()
    const request: RuleEdit = { section: 'dimensions', value: definition.dimensions[0] }
    const view = render(open(request))
    await user.click(screen.getByRole('button', { name: 'JSON' }))
    const edit = screen.getByLabelText('Parameter JSON')
    const replace = (values: unknown) =>
      fireEvent.change(edit, { target: { value: JSON.stringify({ ...request.value, values }) } })
    replace(1)
    await user.click(screen.getByRole('button', { name: 'Form' }))
    expect(screen.getByRole('alert').textContent).toContain('Check the JSON')
    replace(['linux', 'mac', 'win'])
    await user.click(screen.getByRole('button', { name: 'Form' }))
    workspace.revision = 4
    view.rerender(open(request))
    expect((screen.getByLabelText('Values') as HTMLTextAreaElement).value).toContain('win')
    expect(screen.getByText(/target changed/)).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    expect(workspace.saveDefinition).not.toHaveBeenCalled()
  })
  it('requires explicit removal and protects referenced declarations', async () => {
    const user = userEvent.setup()
    render(open({ section: 'actions', value: action }))
    await user.click(screen.getByRole('button', { name: 'Remove' }))
    expect(screen.getByText('Expected behavior · File found')).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'Remove operation' }))
    expect(workspace.saveDefinition).not.toHaveBeenCalled()
  })
})
