// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { RevisionDiff, RevisionEditor } from './Revisions'
import { newProgram } from './definitions'

const role = {
  key: 'result_parser',
  kind: 'parser',
  ownership: 'default',
  name: 'Parser',
  caller: '',
  description: '',
  digest: '',
  content: '{}',
} as const
const program = newProgram(role, [])
const saveDefinition = vi.fn()
const notice = vi.fn()
let revision = 1
vi.mock('../../workspace', () => ({
  useWorkspace: () => ({
    canWrite: true,
    stale: false,
    saveDefinition,
    notice,
    revision,
    catalog: { roles: [role] },
    snapshot: { definition: { programs: [], agents: [] } },
  }),
}))

beforeEach(() => {
  revision = 1
  saveDefinition.mockReset()
  notice.mockReset()
})
afterEach(cleanup)

function Editor() {
  return (
    <RevisionEditor role={role} initial={program} title="Clone parser" creating onClose={vi.fn()}>
      {(draft) => <span>{draft.content}</span>}
    </RevisionEditor>
  )
}

it('checks identities before applying JSON edits and sends only the reviewed revision', async () => {
  const user = userEvent.setup()
  render(<Editor />)
  await user.click(screen.getByRole('button', { name: 'JSON' }))
  const textarea = screen.getByLabelText('Parser JSON')
  fireEvent.change(textarea, {
    target: { value: JSON.stringify({ ...program, parent: 'test_executor' }) },
  })
  await user.click(screen.getByRole('button', { name: 'Review changes' }))
  expect(screen.getByRole('alert').textContent).toContain('origin unchanged')
  expect(saveDefinition).not.toHaveBeenCalled()
  expect(notice).not.toHaveBeenCalled()
  const edited = { ...program, content: 'revised' }
  fireEvent.change(textarea, { target: { value: JSON.stringify(edited) } })
  await user.click(screen.getByRole('button', { name: 'Review changes' }))
  expect(screen.getByText('revised')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  await waitFor(() =>
    expect(saveDefinition).toHaveBeenCalledWith(
      { agents: [], programs: [edited] },
      expect.stringContaining(program.key),
      1,
    ),
  )
  expect(notice).toHaveBeenCalledWith('Program ' + program.key + ' saved as inactive.')
})

it('prevents overwriting later Target edits and preserves the local draft', async () => {
  const { rerender } = render(<Editor />)
  fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Local draft' } })
  revision++
  rerender(<Editor />)
  expect(screen.getByDisplayValue('Local draft')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Save changes' }).hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('status').textContent).toContain('This Target changed')
})

it('only displays changed lines and renders untrusted content as text', () => {
  const { container } = render(<RevisionDiff before={'a\nb\nend'} after={'a\n<img src=x>\nend'} />)
  expect(container.querySelector('img')).toBeNull()
  expect(container.querySelector('del')?.textContent).toBe('− b')
  expect(container.querySelector('ins')?.textContent).toBe('+ <img src=x>')
})
