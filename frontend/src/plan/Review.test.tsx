// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Gaps, Maintenance, type PlanData } from './Review'

afterEach(cleanup)

it('reports incomplete inputs separately from unresolved assessment answers', async () => {
  const user = userEvent.setup()
  const open = vi.fn()
  const data: PlanData = {
    revision: 'snapshot', existing: null, inventory: null, scope: null, maintenance: null,
    assessment: {
      source_revision: 'source', summary: '', gaps: [], operations: [],
      answers: [
        { question_id: 'P2', status: 'unknown', subject: 'product', unresolved: 'Which release?', answer: '', evidence: [] },
        { question_id: 'Q9', status: 'inapplicable', subject: 'product', unresolved: '', answer: '', evidence: [] },
      ],
    },
  }
  render(<Gaps data={data} open={open} openCase={vi.fn()} />)
  expect(screen.getByText(/comparison is partial/)).toBeTruthy()
  expect(screen.queryByText(/Q9/)).toBeNull()
  await user.click(screen.getByText('P2 · product'))
  expect(open).toHaveBeenCalledWith('answers', 'P2/product')
})

it('opens a maintenance proposal at the test revision and variant it examined', async () => {
  const user = userEvent.setup()
  const navigate = vi.fn()
  const data = {
    source_revision: 'source', test_revision: 'saved', gaps: [],
    proposals: [{
      case_id: 'rename', revision: 2, suite_id: 'files', variant_id: 'viewer',
      check_ids: ['state'], operation_ids: [], obligation_ids: [], method: 'example',
      fixtures: ['document'], related_cases: [], action: 'Review fixture', scope: 'Documents', reason: 'Changed path',
    }],
  }
  render(<Maintenance data={data} open={vi.fn()} navigate={navigate}
    review={{ selected: 'rename/2/viewer/state/Review fixture/Changed path', select: vi.fn(), filters: {}, setFilters: vi.fn() }} />)
  await user.click(screen.getByText('rename · r2'))
  expect(navigate).toHaveBeenCalledWith('suites', { case_id: 'rename', variant: 'viewer', revision: 'saved' })
})
