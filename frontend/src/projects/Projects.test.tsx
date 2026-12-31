// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import type { Product, ProjectsProps } from '../types'
import { Projects } from './index'

function product(id: string): Product {
  return {
    id, name: id, source: '/work/' + id, tests: '/tests/' + id, head: 'abc', source_revision: 'def',
    updated_at: '', inputs: [], include: [], exclude: [], inspect_tests: false, targets: [], notes: '',
    budget: { max_cases: 12, max_agent_turns: 5, parallel: 1, timeout_secs: 120, runner_secs: 30, max_bytes: 65536 },
  }
}

function props(products: Product[]): ProjectsProps {
  return { products, params: {}, navigate: vi.fn(), refresh: vi.fn(), selectProduct: vi.fn(), setContext: vi.fn() }
}

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

test('product links open a plan and settings links identify the exact product', async () => {
  const user = userEvent.setup()
  const products = [product('first'), product('second')]
  const page = props(products)
  render(<Projects {...page} />)
  await user.click(screen.getByRole('button', { name: 'second' }))
  expect(page.selectProduct).toHaveBeenCalledWith(products[1])
  await user.click(screen.getByRole('button', { name: 'Settings for first' }))
  expect(page.navigate).toHaveBeenCalledWith('projects', { action: 'edit', id: 'first' })
  await user.click(screen.getByRole('button', { name: 'Add product' }))
  expect(page.navigate).toHaveBeenLastCalledWith('projects', { action: 'new' })
})

test('empty workspaces open registration and stale product links cannot redirect edits', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json([])))
  const { rerender } = render(<Projects {...props([])} />)
  expect(screen.getByRole('heading', { name: 'Add your first product' })).toBeTruthy()
  await screen.findByText('No hosts configured.')
  const page = props([product('first'), product('second')])
  for (const id of ['first', 'second']) {
    rerender(<Projects {...page} params={{ action: 'edit', id }} />)
    await screen.findByText('No hosts configured.')
    expect((screen.getByLabelText('Product name') as HTMLInputElement).value).toBe(id)
  }
  rerender(<Projects {...page} params={{ action: 'edit', id: 'unknown' }} />)
  expect(screen.getByRole('alert').textContent).toContain('unavailable')
  expect(screen.queryByLabelText('Product name')).toBeNull()
})

test('a missing test repository is visible in the list and settings without hiding other products', async () => {
  const user = userEvent.setup()
  vi.stubGlobal('fetch', vi.fn(async () => Response.json([])))
  const page = props([{ ...product('first'), head: '' }, product('second')])
  const { rerender } = render(<Projects {...page} />)
  expect(screen.getByText('Test repository unavailable')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'second' })).toBeTruthy()
  const params = { action: 'edit', id: 'first' }
  rerender(<Projects {...page} params={params} />)
  expect(screen.getByRole('alert').textContent).toContain('Test repository unavailable')
  await user.click(screen.getByRole('button', { name: 'Refresh status' }))
  expect(page.refresh).toHaveBeenCalledOnce()
  rerender(<Projects {...page} products={[product('first')]} params={params} />)
  expect(screen.queryByRole('alert')).toBeNull()
})
