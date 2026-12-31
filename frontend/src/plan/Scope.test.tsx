// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import { useState } from 'react'
import userEvent from '@testing-library/user-event'
import { Scope, type ScopeData } from './Scope'

afterEach(cleanup)

const scope: ScopeData = {
  source_revision: 'abc', test_revision: 'def', catalog_version: 1,
  budget: { max_cases: 2, runner_secs: 15, estimated_secs: 10, unpriced: 1 },
  obligations: ['B', 'C', 'A'].map(id => ({
    id, operation_id: 'save', surface_ids: [], suite: 'Documents', actor: 'Editor', variant: id,
    initial_state: 'New document', event: 'Save', observation: 'Read', expected: 'Saved', prohibited: '',
    risk: 'Data loss', boundary: 'Service', method: 'example', implementation: 'service',
    observations: ['saved'], purpose: 'release', evidence: [], existing_tests: [], decision: 'include',
    required: true, consequence: 5, direct_impact: true, estimate_secs: id === 'B' ? null : 5,
    reason: 'Policy', activate_when: '', selected: id !== 'B', selection_reason: id === 'B' ? 'Unknown cost' : 'Fits',
  })),
  selected: ['C', 'A'], required_obligations: ['A', 'B', 'C'], gaps: [],
}

it('preserves the selection order and exposes required omissions and their cost', async () => {
  const select = vi.fn()
  const user = userEvent.setup()
  render(<Scope scope={scope} open={vi.fn()} openCase={vi.fn()} reviewLinks={vi.fn()}
    review={{ selected: 'B', select, filters: {}, setFilters: vi.fn() }} />)
  expect(screen.getAllByText(/Save ·/).map(el => el.textContent)).toEqual(['Save · C', 'Save · A', 'Save · B'])
  expect(screen.getByRole('button', { name: /Required · omitted/ })).toBeTruthy()
  expect(screen.getByText('No estimate')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Review omissions' }))
  expect(select).toHaveBeenCalledWith()
})

it('filters missing requirements by behavior and keeps unresolved decisions searchable', async () => {
  const user = userEvent.setup()
  const select = vi.fn()
  const data: ScopeData = {
    ...scope, selected: ['C'], required_obligations: ['A', 'B', 'C', 'lost'],
    obligations: scope.obligations.map(row => row.id === 'A'
      ? { ...row, decision: 'needs_decision', selected: false, reason: 'Confirm format' } : row),
  }
  function Example() {
    const [filters, setFilters] = useState<Record<string, string>>({})
    return <Scope scope={data} open={vi.fn()} openCase={vi.fn()} reviewLinks={vi.fn()}
      review={{ select, filters, setFilters }} />
  }
  render(<Example />)
  expect(screen.getByText('Missing decision records · 1')).toBeTruthy()
  expect(screen.queryByText(/Omissions from earlier tasks/)).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Review omissions' }))
  expect(screen.getByText('Confirm format')).toBeTruthy()
  expect(screen.queryByText('Save · C')).toBeNull()
  const search = screen.getByRole('searchbox')
  await user.type(search, 'unknown cost')
  await user.click(screen.getByRole('button', { name: /Save · B/ }))
  expect(select).toHaveBeenCalledWith('B')
  await user.clear(search)
  expect(screen.queryByText('Save · C')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Show all decisions' }))
  expect(screen.getByText('Save · C')).toBeTruthy()
})

it('links a previous requirement only to tasks and interfaces in this assessment', async () => {
  const user = userEvent.setup()
  const open = vi.fn()
  const data: ScopeData = { ...scope, obligations: scope.obligations.map(row => row.id === 'B'
    ? { ...row, decision: 'needs_decision', surface_ids: ['old', 'current'] } : row) }
  render(<Scope scope={data} open={open} openCase={vi.fn()} reviewLinks={vi.fn()}
    operations={[{ id: 'edit', title: 'Edit the draft', surface_ids: ['save'] },
      { id: 'copy', title: 'Save a copy', surface_ids: ['save-as'] }]}
    surfaces={[{ id: 'current' }]}
    review={{ selected: 'B', select: vi.fn(), filters: {}, setFilters: vi.fn() }} />)
  expect(screen.getByRole('button', { name: /Needs a decision · earlier task/ })).toBeTruthy()
  expect(screen.getByText(/Omissions from earlier tasks · 1\./)).toBeTruthy()
  expect(screen.getByText(/No matching task/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: /^(old|save|Save a copy)$/ })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Edit the draft' }))
  expect(open).toHaveBeenCalledWith('operations', 'edit')
  await user.click(screen.getByRole('button', { name: 'current' }))
  expect(open).toHaveBeenCalledWith('surfaces', 'current')
})

it('links only case descriptions that reference the selected obligation', async () => {
  const openCase = vi.fn()
  const reviewLinks = vi.fn()
  const user = userEvent.setup()
  const base = { schema_version: 1, suite_id: 'documents', revision: 2 }
  render(<Scope scope={scope} open={vi.fn()} openCase={openCase} reviewLinks={reviewLinks}
    review={{ selected: 'C', select: vi.fn(), filters: {}, setFilters: vi.fn() }}
    tree={{ cases: [
      { ...base, id: 'one', title: 'Coalesced', obligation_ids: ['A', 'C'] },
      { ...base, id: 'two', title: 'Unrelated', obligation_ids: ['B'] },
      { ...base, id: 'three', title: 'Separate', obligation_ids: ['C'] },
    ], verified_obligations: { one: ['A'], three: ['C'] } }} />)
  expect(screen.queryByText(/Unrelated/)).toBeNull()
  expect(screen.getByText('Unverified check links').parentElement?.textContent).toContain('Coalesced')
  expect(screen.getByText('Verified check links').parentElement?.textContent).toContain('Separate')
  await user.click(screen.getByRole('button', { name: 'Review links for Coalesced' }))
  expect(reviewLinks).toHaveBeenCalledWith('one')
  await user.click(screen.getByText('Coalesced · r2'))
  expect(openCase).toHaveBeenCalledWith('one')
})

it('shows the owner, repair reference and return condition for a deferral', () => {
  const data: ScopeData = { ...scope, obligations: scope.obligations.map(row => row.id === 'B'
    ? { ...row, decision: 'defer', owner: 'Files team', repair_reference: 'ISSUE-19', activate_when: 'Fixture fixed' }
    : row) }
  render(<Scope scope={data} open={vi.fn()} openCase={vi.fn()} reviewLinks={vi.fn()}
    review={{ selected: 'B', select: vi.fn(), filters: {}, setFilters: vi.fn() }} />)
  expect(screen.getByText('Files team')).toBeTruthy()
  expect(screen.getByText('ISSUE-19')).toBeTruthy()
  expect(screen.getByText('Fixture fixed')).toBeTruthy()
})
