// @vitest-environment jsdom
import { useState } from 'react'
import { afterEach, expect, it } from 'vitest'
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { VariantChooser } from './VariantChooser'
import type { Variant } from './records'

afterEach(cleanup)

const variants: Variant[] = [
  { id: 'first', inputs: { size: 1, field: 'omit', user: 'owner' }, expected: { saved: 1 } },
  { id: 'second', inputs: { size: 1, field: null, user: 'owner' }, expected: { saved: null } },
  { id: 'third', inputs: { size: 2, field: 'omit', user: 'viewer' }, expected: { saved: 2 } }
]

function Family() {
  const [selected, select] = useState('first')
  const [filters, filter] = useState<Record<string, string>>({})
  return <VariantChooser variants={variants} selected={selected} onSelect={select} filters={filters} onFilter={filter}/>
}

it('switches axes, selects among grouped outcomes, filters and sorts without changing the selection', async () => {
  const user = userEvent.setup()
  render(<Family/>)
  await user.click(screen.getByRole('button', { name: 'Matrix' }))
  await user.selectOptions(screen.getByLabelText('Column'), 'user')
  const cell = screen.getByText('2 variants').closest('td')!
  expect(within(cell).getByText('null')).toBeTruthy()
  await user.click(within(cell).getByRole('button', { name: /second/ }))
  await user.selectOptions(screen.getByLabelText('Filter field'), '"omit"')
  expect(screen.getByRole('status').textContent).toContain('exclude the selected variant')
  await user.click(screen.getByRole('button', { name: 'Table' }))
  await user.click(screen.getByRole('button', { name: 'Clear filters' }))
  await user.click(screen.getByRole('button', { name: 'Variant' }))
  expect(screen.getByRole('button', { name: 'second' }).getAttribute('aria-pressed')).toBe('true')
})

it('omits repeated setup, inputs and expectations from the differences table', () => {
  const shared = variants.map(v => ({ ...v, setup: 'Connect', inputs: { ...v.inputs, port: 30 },
    expected: { ...v.expected, connected: true } }))
  const props = { selected: 'second', onSelect: () => {}, filters: {}, onFilter: () => {} }
  const { rerender } = render(<VariantChooser {...props} variants={shared}/>)
  expect(screen.getAllByRole('columnheader').map(cell => cell.textContent?.trim()))
    .toEqual(['Variant', 'size', 'field', 'user', 'Expected saved'])
  rerender(<VariantChooser {...props} variants={[...shared, { ...shared[0], id: 'fourth', setup: 'Restart' }]}/>)
  expect(screen.getByRole('columnheader', { name: 'Extra setup' })).toBeTruthy()
})
