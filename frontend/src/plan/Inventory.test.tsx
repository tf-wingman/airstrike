// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Inventory, type InventoryData } from './Inventory'

afterEach(cleanup)
const review = { select: vi.fn(), filters: {}, setFilters: vi.fn() }

it('distinguishes withheld test access from an unexamined repository', () => {
  const data: InventoryData = { assessment: null, inventory: null, existing: null }
  const { rerender } = render(<Inventory kind="tests" data={data} open={vi.fn()} review={review} />)
  expect(screen.getByText(/No inventory saved/)).toBeTruthy()
  const existing = {
    repository: 'product', source_revision: 'rev', access: 'withheld',
    tests: [], suites: [], companions: [], gaps: [],
  }
  rerender(<Inventory kind="tests" data={{ ...data, existing }} open={vi.fn()} review={review} />)
  expect(screen.getByText(/withheld/)).toBeTruthy()
  expect(screen.getByText(/Unavailable checks remain unknown/)).toBeTruthy()
})

it('links an assessment answer to the right question and product operation', async () => {
  const open = vi.fn()
  const user = userEvent.setup()
  const data: InventoryData = {
    existing: null, inventory: null,
    assessment: {
      summary: 'Documents', source_revision: 'rev', gaps: [],
      operations: [{
        id: 'rename', title: 'Rename', area: 'Edit', actor: 'Viewer', resource: 'Document',
        preconditions: '', action: 'Rename', expected: 'Refusal', prohibited: 'Write',
        observation: 'Read', basis: 'contract', risk: '', configurations: [], surface_ids: [],
        evidence: [], questions: ['Q4'],
      }],
      answers: [{
        question_id: 'Q4', subject: 'rename', status: 'conflicting', answer: 'Conflicting sources',
        evidence: ['api.md:5'], unresolved: 'Can a viewer rename the document?',
      }],
    },
  }
  const { rerender } = render(<Inventory kind="answers" data={data} open={open} review={{ ...review, selected: 'Q4/rename' }} />)
  expect(screen.getByText('api.md:5')).toBeTruthy()
  await user.click(screen.getByText('Q4'))
  expect(open).toHaveBeenCalledWith('questions', 'Q4')
  await user.click(screen.getByText('rename'))
  expect(open).toHaveBeenCalledWith('operations', 'rename')
  rerender(<Inventory kind="operations" data={data} open={open} review={{ ...review, selected: 'rename' }} />)
  await user.click(screen.getByText('Q4/rename'))
  expect(open).toHaveBeenCalledWith('answers', 'Q4/rename')
})
