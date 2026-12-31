// @vitest-environment jsdom
import { useState } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import { CaseFields } from './CaseFields'
import type { DraftCase } from './draft'
import type { Tree } from './records'

const tree: Tree = {
  head: 'head', revision: 'head', suites: [], cases: [], accepted: {}, diagnostics: {}, profiles: [], bindings: [], files: [], procedures: []
}
function CaseForm() {
  const [value, set] = useState<DraftCase>({
    id: 'write', title: 'Write', suite_id: 'files', schema_version: 1, revision: 1, parameters: [],
    fixtures: [], rules: [], steps: [], variants: [{ id: 'one', inputs: [], expected: [] }]
  })
  return <CaseFields tree={tree} value={value} set={set}/>
}

afterEach(() => { cleanup(); vi.restoreAllMocks() })

it('uses the method catalog and keeps new variant inputs open while typing their ID', async () => {
  vi.spyOn(api, 'get').mockResolvedValue({
    methods: [{ id: 'example', version: 1, title: 'Example', instructions: 'Pick one value.', required: ['value'], example: { value: 1 } }],
    implementations: [{ id: 'service', version: 1, title: 'Service', methods: ['example'] }]
  })
  const user = userEvent.setup()
  render(<CaseForm/>)
  await screen.findByText('Example · v1')
  await user.selectOptions(screen.getByLabelText('Test method'), 'example')
  await user.click(screen.getByRole('button', { name: 'Add required names · value' }))
  expect((screen.getByLabelText('Name') as HTMLInputElement).value).toBe('value')
  expect((screen.getByLabelText('JSON value') as HTMLInputElement).value).toBe('')
  await user.click(screen.getByRole('button', { name: 'Add variant' }))
  const field = screen.getAllByLabelText('Variant ID')[1] as HTMLInputElement
  await user.type(field, 'second')
  expect(field.closest('details')?.open).toBe(true)
  await user.click(screen.getByRole('button', { name: 'Add step' }))
  await user.click(screen.getByRole('button', { name: 'Add check' }))
  expect((screen.getByLabelText('Required check') as HTMLInputElement).checked).toBe(true)
  expect((screen.getByLabelText('Shared expectation') as HTMLInputElement).value).toBe('')
})
