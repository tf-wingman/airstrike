// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import { themes } from '../theme'
import type { Product } from '../types'
import { Navigation, ProductPicker } from './WorkspaceMenu'

afterEach(cleanup)

test('the user can dismiss or select a palette from the keyboard without navigating', async () => {
  const user = userEvent.setup()
  const navigate = vi.fn()
  const setTheme = vi.fn()
  render(<Navigation section="projects" close={vi.fn()} navigate={navigate} theme={themes[0]} setTheme={setTheme} />)
  const toggle = screen.getByRole('button', { name: 'Theme' })
  toggle.focus()
  await user.keyboard('{Enter}{Tab}')
  expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Material Light', pressed: true }))
  await user.keyboard('{Escape}')
  expect(document.activeElement).toBe(toggle)
  expect(screen.queryByRole('group')).toBeNull()
  await user.keyboard('{Enter}{Tab}{Tab}{Enter}')
  expect(setTheme).toHaveBeenCalledWith('material-dark')
  expect(navigate).not.toHaveBeenCalled()
  expect(document.activeElement).toBe(toggle)
})

test('the product picker targets a stable record even when names match', async () => {
  const user = userEvent.setup()
  const selectProduct = vi.fn()
  const products = ['first', 'second'].map(id => ({
    id, name: 'Viewer', source_revision: 'abcdef123456789', tests: '/tests/' + id,
  } as Product))
  render(<ProductPicker product={products[0]} products={products} selectProduct={selectProduct} navigate={vi.fn()} />)
  expect(screen.getByText('Current source').title).toBe('abcdef123456789')
  expect(screen.getByText('abcdef123456')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Switch product from Viewer' }))
  await user.click(screen.getByTitle('/tests/second'))
  expect(selectProduct).toHaveBeenCalledWith(products[1])
  expect(screen.queryByRole('group')).toBeNull()
})
