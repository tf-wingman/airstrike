// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api, ApiError } from '../api'
import { Editor } from './Editor'
import type { CaseRecord, Tree } from './records'

const record: CaseRecord = {
  id: 'rename', revision: 3, schema_version: 1, suite_id: 'write', title: 'Rename',
  variants: [{ id: 'viewer', expected: { saved: null } }], steps: []
}
const tree: Tree = {
  head: 'original', revision: 'original', cases: [record], procedures: [], files: ['cases/rename.json'],
  suites: [{ id: 'write', title: 'Write', schema_version: 1, revision: 1, boundary: '', purpose: '', setup: '', case_ids: [record.id] }],
  bindings: [], profiles: [], diagnostics: {}, accepted: { rename: 3 }
}
const setup = () => {
  vi.spyOn(api, 'get').mockImplementation(async path =>
    path === '/api/catalog' ? { methods: [], implementations: [] } : { content: JSON.stringify({ ...record, title: 'Updated' }) })
  const props = { endpoint: '/api/projects/p', tree, record, params: { variant: 'viewer' },
    navigate: vi.fn(), refresh: vi.fn(), setContext: vi.fn() }
  const view = render(<Editor {...props}/>)
  fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Revised' } })
  fireEvent.change(screen.getByLabelText('Reason for change'), { target: { value: 'Clarify name' } })
  return { ...view, props }
}
afterEach(() => { cleanup(); vi.restoreAllMocks() })

it('saves a draft at the displayed Git and family revisions and keeps the selected variant', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue({ revision: 'next', value: { ...record, title: 'Revised', revision: 4 } })
  const { props } = setup()
  await user.click(screen.getByLabelText('JSON value'))
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({
    case_id: 'rename', variant: 'viewer', check_id: 'saved', dirty: true, focused_field: 'JSON value', revision: 'original'
  }))
  await user.click(screen.getByRole('button', { name: 'Save draft' }))
  expect(post).toHaveBeenCalledTimes(1)
  expect(post).toHaveBeenCalledWith('/api/projects/p/assets', {
    base: 'original', path: 'cases/rename.json', reason: 'Clarify name',
    value: expect.objectContaining({ revision: 3, title: 'Revised', variants: [{ id: 'viewer', inputs: {}, expected: { saved: null } }] })
  })
  expect(props.setContext).toHaveBeenLastCalledWith({ dirty: false })
  expect(props.navigate).toHaveBeenCalledWith('suites', { revision: 'next', case_id: 'rename', suite: 'write', variant: 'viewer' })
})

it('keeps unsaved work across refresh and conflict without rebasing or writing twice', async () => {
  const post = vi.spyOn(api, 'post').mockRejectedValue(new ApiError(409, 'Conflict'))
  const { props, rerender } = setup()
  rerender(<Editor {...props} record={{ ...record, title: 'Updated' }} tree={{ ...tree, revision: 'other', head: 'other' }}/>)
  await userEvent.click(screen.getByRole('button', { name: 'Save draft' }))
  await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('unsaved'))
  expect((screen.getByLabelText('Title') as HTMLInputElement).value).toBe('Revised')
  expect(await screen.findByText('"Updated"')).toBeTruthy()
  expect(post.mock.calls[0][1]).toMatchObject({ base: 'original' })
  expect((screen.getByRole('button', { name: 'Save draft' }) as HTMLButtonElement).disabled).toBe(true)
  expect(props.navigate).not.toHaveBeenCalled()
})

it.each(['save', 'cancel'])('keeps the shared suite and bound check after %s', async action => {
  vi.spyOn(api, 'get').mockResolvedValue({ methods: [], implementations: [] })
  const shared = { ...tree.suites[0], id: 'shared' }
  const linked = { ...record, steps: [{ id: 'read', action: 'Read', checks: [
    { id: 'saved', observed: 'saved', comparison: 'eq', evidence: 'File' }
  ] }] }
  const navigate = vi.fn()
  const setContext = vi.fn()
  const params = { suite: 'shared', variant: 'viewer', check_id: 'saved', step_id: 'read' }
  render(<Editor endpoint="/api/projects/p" tree={{ ...tree, suites: [...tree.suites, shared] }}
    params={params} record={linked} setContext={setContext} navigate={navigate} refresh={vi.fn()}/>)
  expect(screen.getByText('shared', { selector: 'code' }).closest('.suite-trail')?.textContent)
    .toContain('shared / rename · Revision 3 · Draft')
  expect(setContext).toHaveBeenLastCalledWith(expect.objectContaining({
    suite: 'shared', variant: 'viewer', check_id: 'saved', focused_field: 'read'
  }))
  if (action === 'save') {
    vi.spyOn(api, 'post').mockResolvedValue({ value: linked, revision: 'new' })
    fireEvent.change(screen.getByLabelText('Title'), { target: { value: 'Revised' } })
    fireEvent.change(screen.getByLabelText('Reason for change'), { target: { value: 'Clarify name' } })
    await userEvent.click(screen.getByRole('button', { name: 'Save draft' }))
    expect(navigate).toHaveBeenCalledWith('suites', { ...params, case_id: 'rename', revision: 'new' })
  } else {
    await userEvent.click(screen.getAllByRole('button', { name: 'Cancel' })[0])
    expect(navigate).toHaveBeenCalledWith('suites', { ...params, case_id: 'rename' })
  }
})

it('moves the keyboard directly between long draft sections and the save control', async () => {
  const user = userEvent.setup()
  setup()
  const jump = screen.getByLabelText('Go to case section')
  await user.selectOptions(jump, 'Actions and checks')
  expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Actions and checks' }))
  await user.selectOptions(jump, 'Review and save')
  expect(document.activeElement).toBe(screen.getByLabelText('Reason for change'))
})
