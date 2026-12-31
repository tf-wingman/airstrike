// @vitest-environment jsdom
import { expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Catalog, type CatalogData } from './Catalog'

it('links only implementation paths declared for a method', async () => {
  const user = userEvent.setup()
  const common = {
    version: 1, boundaries: ['function'], observations: ['return'], tools: 'pytest',
    fixtures: '', execution: 'Call', collection: 'List functions', evidence: 'Return', cleanup: 'Close',
  }
  const data: CatalogData = {
    version: 1, questions: [],
    methods: [{
      id: 'boundary', version: 1, title: 'Boundary', instructions: 'Check both sides.',
      applicability: 'Limits', required: ['limit'], example: { limit: 0 },
    }],
    implementations: [
      { ...common, id: 'direct', title: 'Direct call', methods: ['boundary'] },
      { ...common, id: 'other', title: 'Other method', methods: [] },
    ],
  }
  const open = vi.fn()
  render(<Catalog data={data} kind="methods" open={open}
    review={{ selected: 'boundary', select: vi.fn(), filters: {}, setFilters: vi.fn() }} />)
  expect(screen.queryByText('Other method')).toBeNull()
  const key = screen.getByText('"limit"')
  expect(key.className).toBe('syntax-keyword')
  expect(key.closest('pre')?.textContent).toBe('{\n  "limit": 0\n}')
  await user.click(screen.getByText('Direct call'))
  expect(open).toHaveBeenCalledWith('implementations', 'direct')
  cleanup()
})
