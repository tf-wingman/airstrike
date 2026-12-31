// @vitest-environment jsdom
import { useState } from 'react'
import { afterEach, expect, it } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Facts, Records } from './Records'

afterEach(cleanup)

const items = Array.from({ length: 38 }, (_, i) => ({
  id: 'op-' + i,
  type: i % 2 ? 'Service' : 'Package',
  source: i === 32 ? '<img src=x onerror=alert(1)>' : 'server.rs',
}))

function Example({ initial }: { initial?: string }) {
  const [selected, select] = useState(initial)
  const [filters, setFilters] = useState<Record<string, string>>({})
  return <Records name="Operations" rows={items} id={row => row.id} title={row => row.id}
    category={row => row.type} details={row => <Facts values={{ Source: row.source }} />}
    review={{ selected, select, filters, setFilters }} />
}

it('opens the exact record from a link and keeps the current page on collapse', async () => {
  const user = userEvent.setup()
  render(<Example initial="op-32" />)
  expect(screen.getByText('Page 2 of 2')).toBeTruthy()
  expect(document.activeElement).toBe(screen.getByRole('button', { expanded: true }))
  expect(screen.getByText(items[32].source)).toBeTruthy()
  expect(document.querySelector('img')).toBeNull()
  await user.click(screen.getByRole('button', { expanded: true }))
  expect(screen.getByText('Page 2 of 2')).toBeTruthy()
  expect(screen.queryByText(items[32].source)).toBeNull()
  await user.click(screen.getByText('Previous'))
  expect(screen.getByText('Page 1 of 2')).toBeTruthy()
})

it('searches evidence on every page, combines filters and clears hidden selection', async () => {
  const user = userEvent.setup()
  render(<Example initial="op-1" />)
  await user.type(screen.getByRole('searchbox'), 'IMG')
  expect(screen.getByText('1 matched')).toBeTruthy()
  expect(screen.getByText('op-32')).toBeTruthy()
  expect(screen.queryByRole('button', { expanded: true })).toBeNull()
  await user.selectOptions(screen.getByRole('combobox'), 'Service')
  expect(screen.getByText('0 matched')).toBeTruthy()
  await user.click(screen.getByText('Clear filters'))
  expect(screen.getByText('1–30 of 38 total')).toBeTruthy()
})

it('does not match a field name that appears in every JSON record', async () => {
  const user = userEvent.setup()
  render(<Example />)
  await user.type(screen.getByRole('searchbox'), 'source')
  expect(screen.getByText('0 matched')).toBeTruthy()
})
