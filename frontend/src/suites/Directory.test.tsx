// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import { Directory, SuiteSheet } from './Directory'
import { ProcedureSheet } from './ProcedureSheet'
import type { CaseRecord, Procedure, Suite, Tree } from './records'

const suite: Suite = {
  schema_version: 1, revision: 1, id: 'write', title: 'Write data', purpose: 'Change record',
  setup: 'A user', boundary: 'CLI', case_ids: ['rename']
}
const record: CaseRecord = { schema_version: 1, revision: 3, id: 'rename', title: 'Rename file', suite_id: 'primary' }
const tree: Tree = {
  head: 'head', revision: 'old', suites: [suite, { ...suite, id: 'primary', title: 'Files' }], cases: [record], procedures: [],
  accepted: {}, profiles: [], bindings: [], diagnostics: {}, files: []
}
afterEach(() => { cleanup(); vi.restoreAllMocks() })

it('opens a shared case in the selected task and snapshot without inflating counts', async () => {
  const navigate = vi.fn()
  const view = render(<Directory params={{}} navigate={navigate} tree={tree} setContext={vi.fn()}/>)
  expect(screen.getByText(/1 distinct case/)).toBeTruthy()
  await userEvent.click(screen.getByRole('button', { name: 'Write data' }))
  expect(navigate).toHaveBeenCalledWith('suites', { suite: 'write', revision: 'old' })
  view.rerender(<SuiteSheet tree={tree} suite={suite} navigate={navigate} search="" setSearch={vi.fn()}/>)
  await userEvent.click(screen.getByRole('button', { name: 'Rename file' }))
  expect(navigate).toHaveBeenCalledWith('suites', { suite: 'write', case_id: 'rename', revision: 'old' })
})

it('pages large case tables and searches across the full snapshot', async () => {
  const user = userEvent.setup()
  const navigate = vi.fn()
  const cases = Array.from({ length: 607 }, (_, i) => ({ ...record, id: 'doc-' + i, title: 'Document ' + i }))
  const large = { ...tree, cases }
  const context = vi.fn()
  const view = render(<Directory params={{ view: 'cases' }} tree={large} navigate={navigate} setContext={context}/>)
  expect(view.container.querySelectorAll('tbody tr')).toHaveLength(30)
  expect(screen.getByText(/of 607/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Next cases' }))
  expect(screen.queryByText('Document 0')).toBeNull()
  const search = screen.getByRole('searchbox')
  await user.type(search, 'Doc-606')
  expect(view.container.querySelectorAll('tbody tr')).toHaveLength(1)
  expect(context).toHaveBeenLastCalledWith({ revision: 'old', filters: { view: 'cases', search: 'Doc-606' } })
  await user.click(screen.getByText('Document 606'))
  expect(navigate).toHaveBeenCalledWith('suites', { case_id: 'doc-606', suite: 'primary', revision: 'old' })
  await user.clear(search)
  expect(screen.getByText('Document 0')).toBeTruthy()
})

it('resolves a journey and links back to the exact case step and earlier revision', async () => {
  const navigate = vi.fn()
  const link = { case_id: 'rename', revision: 1, variant_id: 'viewer', step_id: 'write', before: 'ready', after: 'done' }
  const procedure: Procedure = {
    schema_version: 1, revision: 2, id: 'change', title: 'Change a file', interface: 'CLI', outcome: 'Saved',
    setup: 'A file', cleanup: 'Remove', steps: [link]
  }
  vi.spyOn(api, 'get').mockResolvedValue([{
    source: link, step: { id: 'write', action: 'Write file' }, inputs: { file: { $output: '1.id' } }, unresolved: []
  }])
  render(<ProcedureSheet endpoint="/api/projects/p" navigate={navigate} record={procedure} revision="old"/>)
  expect(await screen.findByText('Write file')).toBeTruthy()
  await userEvent.click(screen.getByRole('button', { name: /rename/ }))
  expect(navigate).toHaveBeenCalledWith('suites', {
    case_id: 'rename', case_revision: '1', revision: 'old', variant: 'viewer', step_id: 'write'
  })
})

it('shows the wait condition and inherited input binding at the step that uses them', async () => {
  const source = { case_id: 'edit', revision: 1, variant_id: 'editor' }
  const create = { case_id: 'create', revision: 1, variant_id: 'new', step_id: 'open', before: 'ready', after: 'open' }
  const write = { ...source, step_id: 'write', before: 'open', after: 'submitted', bindings: { file: '1.id' } }
  const read = { ...source, step_id: 'read', before: 'submitted', after: 'confirmed' }
  const procedure: Procedure = {
    schema_version: 1, revision: 1, id: 'save', title: 'Verify saved file', interface: 'CLI', outcome: 'Saved',
    setup: 'A user', cleanup: 'Remove file', steps: [create, write, read]
  }
  const inputs = { file: { $output: '1.id' }, encoding: 'UTF-8' }
  vi.spyOn(api, 'get').mockResolvedValue([
    { source: create, step: { id: 'open', action: 'Create file', captures: ['id'] }, inputs: {}, bindings: {}, unresolved: [] },
    { source: write, step: { id: 'write', action: 'Write file', inputs: ['file'] }, inputs, bindings: write.bindings, unresolved: [] },
    { source: read, step: { id: 'read', action: 'Read saved file', operation: 'reopen', inputs: ['file', 'encoding'],
      after: 'Write acknowledged', timeout_ms: 500 }, inputs, bindings: write.bindings, unresolved: [] }
  ])
  render(<ProcedureSheet endpoint="/api/projects/p" navigate={vi.fn()} record={procedure} revision="old"/>)
  await screen.findByText('Read saved file')
  const step = within(screen.getAllByRole('listitem')[2])
  expect(step.getByText('Write acknowledged')).toBeTruthy()
  expect(step.getByText('500 ms')).toBeTruthy()
  expect(step.getByText('confirmed')).toBeTruthy()
  expect(step.getByText('reopen')).toBeTruthy()
  expect(step.getByText('file, encoding')).toBeTruthy()
  expect(step.getByText('file ← 1.id')).toBeTruthy()
})
