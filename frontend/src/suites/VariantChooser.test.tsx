// @vitest-environment jsdom
import { useState } from 'react'
import { expect, it } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { VariantChooser } from './VariantChooser'
import type { Variant } from './records'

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
