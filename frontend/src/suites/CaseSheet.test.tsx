// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import { CaseSheet } from './CaseSheet'
import type { CaseRecord, Tree } from './records'

const record: CaseRecord = {
  id: 'rename', revision: 5, schema_version: 1, title: 'Change name', suite_id: 'write',
  variants: [{ id: 'viewer', inputs: { actor: 'viewer' } }], obligation_ids: ['refusal'],
  method: 'property', parameters: { domain: 'All viewers', trials: 30, replay: 'seed 2' },
  steps: [{ id: 'request', action: 'Send request', control: 'pause', timeout_ms: 1000, checks: [
    { id: 'code', observed: 'Status', comparison: 'eq', evidence: 'Reply' },
    { id: 'saved', observed: 'Name', comparison: 'eq', evidence: 'File' },
    { id: 'display', observed: 'Label', comparison: 'eq', evidence: 'Screenshot', manual_by: 'Owner' }
  ] }]
}
const tree: Tree = {
  head: 'new', revision: 'old', suites: [], procedures: [], cases: [record],
  accepted: {}, diagnostics: {}, profiles: [], bindings: [], files: []
}
const selected = { variant: 'viewer', filters: {} }
afterEach(() => { cleanup(); vi.restoreAllMocks() })

it('requests the pinned resolution and shows each check, attribution, pause and missing expectation', async () => {
  const user = userEvent.setup()
  const query = vi.spyOn(api, 'get').mockResolvedValue({
    case_id: record.id, revision: 5, variant: record.variants![0], unresolved: ['display'],
    steps: [{ ...record.steps![0], checks: record.steps![0].checks!.map(c => ({
      ...c, expected: c.id === 'code' ? 403 : c.id === 'saved' ? null : undefined
    })) }]
  })
  const select = vi.fn()
  const navigate = vi.fn()
  render(<CaseSheet tree={tree} record={record} endpoint="/api/projects/p" selected={selected} select={select} navigate={navigate}/>)
  expect((await screen.findByText('403')).tagName).toBe('CODE')
  expect(query.mock.calls[0][0]).toBe('/api/projects/p/resolve?case_id=rename&variant=viewer&revision=old')
  for (const label of ['Pause', '1000 ms', 'null', 'Missing expectation', 'Manual · Owner', 'Generated inputs', '"seed 2"']) {
    expect(screen.getByText(label)).toBeTruthy()
  }
  await user.click(screen.getByRole('button', { name: 'saved' }))
  expect(select).toHaveBeenCalledWith({ ...selected, check_id: 'saved' })
  await user.click(screen.getByRole('button', { name: 'refusal' }))
  expect(navigate).toHaveBeenCalledWith('plan', { view: 'scope', object_id: 'refusal', revision: 'old' })
})

it('keeps the shared checks visible when resolution is unavailable', async () => {
  vi.spyOn(api, 'get').mockRejectedValue(new Error('Missing rule'))
  render(<CaseSheet tree={tree} record={record} endpoint="/api/projects/p" selected={selected} select={vi.fn()} navigate={vi.fn()}/>)
  expect((await screen.findByRole('alert')).textContent).toContain('Missing rule')
  expect(screen.getAllByText('Missing expectation')).toHaveLength(3)
})
