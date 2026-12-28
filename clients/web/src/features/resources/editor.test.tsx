// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { Editor, Selection } from './editor'
import { newHost, newResource } from './records'

const state = {
  target: { archived: false },
  snapshot: { definition: { hosts: [newHost()], resources: [newResource()] } },
  isOwner: true,
  canWrite: true,
  revision: 7,
  saveDefinition: vi.fn(),
}
vi.mock('../../workspace', () => ({ useWorkspace: () => state }))

afterEach(cleanup)
beforeEach(() => {
  state.revision = 7
  state.isOwner = true
  state.snapshot.definition.hosts = [newHost()]
  state.saveDefinition.mockReset()
})

const open = (onSaved = vi.fn()) => (
  <Editor creating initial={newHost()} onClose={vi.fn()} onSaved={onSaved}>
    {(host, patch) => (
      <label>
        Platform
        <input value={host.platform} onChange={(e) => patch({ platform: e.target.value })} />
      </label>
    )}
  </Editor>
)

describe('definition editor', () => {
  it('keeps the form and JSON synchronized and saves the complete captured revision', async () => {
    const user = userEvent.setup()
    const saved = vi.fn()
    render(open(saved))
    expect(screen.queryByText(/sets its origin/)).toBeNull()
    await user.type(screen.getByLabelText('Name'), 'Local Test')
    await user.click(screen.getByRole('button', { name: 'JSON' }))
    const editor = screen.getByLabelText('Host JSON') as HTMLTextAreaElement
    const value = { ...JSON.parse(editor.value), platform: 'linux' }
    fireEvent.change(editor, { target: { value: JSON.stringify(value) } })
    await user.click(screen.getByRole('button', { name: 'Form' }))
    expect((screen.getByLabelText('Platform') as HTMLInputElement).value).toBe('linux')
    await user.click(screen.getByRole('button', { name: 'Add host' }))
    expect(saved).toHaveBeenCalledWith(expect.objectContaining({ key: 'local-test' }))
    expect(state.saveDefinition).toHaveBeenCalledWith(
      {
        ...state.snapshot.definition,
        hosts: [newHost(), value],
      },
      'Add host local-test',
      7,
    )
  })

  it.each(['inferred', 'approved'] as const)(
    'explains edits to an %s host and preserves its origin during a JSON review',
    async (origin) => {
      const user = userEvent.setup()
      const initial = { ...newHost(), key: 'runner', name: 'Runner', origin }
      state.snapshot.definition.hosts = [initial]
      render(
        <Editor creating={false} initial={initial} onClose={vi.fn()} onSaved={vi.fn()}>
          {() => null}
        </Editor>,
      )
      expect(
        screen.getByText('Saving changes to this ' + origin + ' host sets its origin to Manual.'),
      ).toBeTruthy()
      expect(screen.queryByLabelText('Origin')).toBeNull()
      await user.click(screen.getByRole('button', { name: 'JSON' }))
      const editor = screen.getByLabelText('Host JSON') as HTMLTextAreaElement
      const record = JSON.parse(editor.value)
      expect(record.origin).toBe(origin)
      delete record.origin
      fireEvent.change(editor, { target: { value: JSON.stringify(record) } })
      await user.click(screen.getByRole('button', { name: 'Save changes' }))
      expect(state.saveDefinition).toHaveBeenCalledWith(
        state.snapshot.definition,
        'Edit host runner',
        7,
      )
    },
  )

  it('preserves the draft when a newer revision arrives and blocks stale saves', async () => {
    const user = userEvent.setup()
    const view = render(open())
    await user.type(screen.getByLabelText('Name'), 'Test VM')
    state.revision++
    view.rerender(open())
    expect(screen.getByText(/target changed/)).toBeTruthy()
    expect((screen.getByLabelText('Name') as HTMLInputElement).value).toBe('Test VM')
    await user.click(screen.getByRole('button', { name: 'Add host' }))
    expect(state.saveDefinition).not.toHaveBeenCalled()
  })

  it('disallows an inventory edit for operators', async () => {
    state.isOwner = false
    render(open())
    expect(screen.getByText(/Only target owners/)).toBeTruthy()
    expect((screen.getByRole('button', { name: 'Add host' }) as HTMLButtonElement).disabled).toBe(
      true,
    )
  })

  it('does not navigate back to a target left during a save', async () => {
    const user = userEvent.setup()
    let resolve!: () => void
    const promise = new Promise<void>((done) => {
      resolve = done
    })
    state.saveDefinition.mockReturnValueOnce(promise)
    const saved = vi.fn()
    const view = render(open(saved))
    await user.type(screen.getByLabelText('Name'), 'New VM')
    await user.click(screen.getByRole('button', { name: 'Add host' }))
    expect(state.saveDefinition).toHaveBeenCalledOnce()
    view.unmount()
    resolve()
    await promise
    expect(saved).not.toHaveBeenCalled()
  })

  it('keeps form edits after server validation errors', async () => {
    const user = userEvent.setup()
    state.saveDefinition.mockRejectedValueOnce(new Error('This profile is already enrolled.'))
    const saved = vi.fn()
    render(open(saved))
    await user.type(screen.getByLabelText('Name'), 'VM')
    await user.click(screen.getByRole('button', { name: 'Add host' }))
    expect((await screen.findByRole('alert')).textContent).toMatch(/already enrolled/)
    expect((screen.getByLabelText('Name') as HTMLInputElement).value).toBe('VM')
    expect(saved).not.toHaveBeenCalled()
  })
})

it('filters long lists without losing selected keys outside the results', async () => {
  const user = userEvent.setup()
  const onChange = vi.fn()
  const submit = vi.fn()
  const items = Array.from({ length: 8 }, (_, i) => ({ key: 'vm-' + i, name: 'Host ' + i }))
  render(
    <form
      onSubmit={(e) => {
        e.preventDefault()
        submit()
      }}
    >
      <Selection
        label="Hosts"
        items={items}
        selected={['vm-1']}
        all="All hosts"
        empty="No hosts"
        onChange={onChange}
      />
      <button type="submit">Save</button>
    </form>,
  )
  await user.type(screen.getByLabelText('Filter hosts'), 'vm-6{Enter}')
  expect(submit).not.toHaveBeenCalled()
  await user.click(screen.getByRole('checkbox', { name: /Host 6/ }))
  expect(onChange).toHaveBeenCalledWith(['vm-1', 'vm-6'])
})
