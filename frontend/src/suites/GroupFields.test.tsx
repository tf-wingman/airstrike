// @vitest-environment jsdom
import { useState } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { ProcedureFields, SuiteFields } from './GroupFields'
import type { DraftProcedure } from './draft'
import type { CaseRecord, Suite, Tree } from './records'

const suite: Suite = {
  id: 'edit', title: 'Edit', schema_version: 1, revision: 1, purpose: '', boundary: '', setup: '', case_ids: ['rename']
}
const record: CaseRecord = {
  id: 'rename', title: 'Rename', schema_version: 1, revision: 4, suite_id: 'edit',
  variants: [{ id: 'owner' }], steps: [{ id: 'save', action: 'Write', captures: ['file'] }]
}
const tree: Tree = {
  head: 'head', revision: 'head', suites: [suite], cases: [record, { ...record, id: 'clear', suite_id: 'other' }],
  accepted: {}, diagnostics: {}, profiles: [], bindings: [], files: [], procedures: []
}
afterEach(cleanup)

it('protects primary membership while adding a shared reference', async () => {
  const set = vi.fn()
  render(<SuiteFields value={suite} set={set} tree={tree}/>)
  expect((screen.getByRole('checkbox', { name: /Primary/ }) as HTMLInputElement).disabled).toBe(true)
  await userEvent.click(screen.getByRole('checkbox', { name: /clear/ }))
  expect(set).toHaveBeenCalledWith({ ...suite, case_ids: ['rename', 'clear'] })
})

function Journey() {
  const [value, set] = useState<DraftProcedure>({
    id: '', schema_version: 1, revision: 1, title: '', interface: '', outcome: '', setup: '', cleanup: '', steps: []
  })
  return <ProcedureFields value={value} set={set} tree={tree} endpoint="/api/projects/test"/>
}

it('pins the selected case and carries state forward when a step is added', async () => {
  const user = userEvent.setup()
  render(<Journey/>)
  await user.click(screen.getByRole('button', { name: 'Add step' }))
  await user.selectOptions(screen.getByLabelText('Case *'), 'rename')
  expect((screen.getByLabelText('Case revision *') as HTMLInputElement).value).toBe('4')
  expect((screen.getByLabelText('Variant *') as HTMLSelectElement).value).toBe('owner')
  expect(screen.getByText('Outputs · file')).toBeTruthy()
  await user.type(screen.getByLabelText('Starting state'), 'ready')
  await user.type(screen.getByLabelText('Ending state'), 'saved')
  await user.click(screen.getByRole('button', { name: 'Add step' }))
  expect((screen.getAllByLabelText('Starting state')[1] as HTMLInputElement).value).toBe('saved')
  await user.click(screen.getByRole('button', { name: 'Move step 2 up' }))
  expect(screen.getByText('The preceding step ends in a different state.')).toBeTruthy()
})
