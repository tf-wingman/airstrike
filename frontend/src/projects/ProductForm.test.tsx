// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import type { Product, ProjectsProps, Settings } from '../types'
import { ProductForm } from './ProductForm'

const settings: Settings = {
  name: 'Example', source: '/work/source', tests: '/work/tests', inputs: [],
  include: ['src', 'docs'], exclude: ['src/omit'], inspect_tests: true, targets: ['local'], notes: '',
  budget: {
    max_cases: 100, max_agent_turns: 100, parallel: 2,
    timeout_secs: 3600, runner_secs: 300, max_bytes: 4194304,
  },
}
const saved = { ...settings, id: 'service', head: 'a', source_revision: 'b', updated_at: '2026-01-01' }

function show(product?: Product) {
  const hosts = [{ id: 'local', build: '42', runners: ['pytest'], capabilities: [], resources: [] }]
  const fetch = vi.fn().mockResolvedValueOnce(Response.json(hosts))
  vi.stubGlobal('fetch', fetch)
  const props: ProjectsProps = {
    products: product ? [product] : [], params: {}, refresh: vi.fn(), setContext: vi.fn(),
    selectProduct: vi.fn(), navigate: vi.fn(),
  }
  render(<ProductForm {...props} product={product} />)
  return { user: userEvent.setup(), fetch, ...props }
}

function fill(name: string | RegExp, value: string) {
  fireEvent.change(screen.getByLabelText(name), { target: { value } })
}

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

test('registers source and permissions, preserving separate repositories, without starting work', async () => {
  const { fetch, selectProduct, setContext, refresh, user } = show()
  fetch.mockResolvedValueOnce(Response.json(saved))
  fill('Product name', settings.name)
  fill(/^Source checkout/, settings.source)
  fill(/^Test repository/, settings.tests)
  fill('Include paths', 'src\n\n docs ')
  fill('Exclude paths', 'src/omit')
  await user.click(screen.getByLabelText(/review of existing tests/))
  await user.click(await screen.findByRole('checkbox', { name: 'local' }))
  expect(setContext).toHaveBeenLastCalledWith({ dirty: true })
  await user.click(screen.getByRole('button', { name: 'Add product' }))
  expect(fetch).toHaveBeenCalledTimes(2)
  const [url, request] = fetch.mock.lastCall!
  expect([url, request.method]).toEqual(['/api/projects', 'POST'])
  expect(JSON.parse(request.body)).toEqual(settings)
  expect(refresh).toHaveBeenCalledOnce()
  expect(setContext).toHaveBeenLastCalledWith({ dirty: false })
  expect(selectProduct).toHaveBeenCalledWith(saved)
})

test('requires an input and drops source-only permissions when switching to a package', async () => {
  const { fetch, user } = show()
  fill('Product name', settings.name)
  fill(/^Test repository/, settings.tests)
  const add = screen.getByRole('button', { name: 'Add product' })
  await user.click(add)
  expect(screen.getByRole('alert').textContent).toContain('source checkout')
  fill(/^Source checkout/, settings.tests)
  await user.click(add)
  expect(screen.getByRole('alert').textContent).toContain('separate repository')
  fill('Include paths', 'src')
  await user.click(screen.getByLabelText(/review of existing tests/))
  fill(/^Source checkout/, '')
  await user.click(screen.getByRole('button', { name: 'Add input' }))
  await user.selectOptions(screen.getByLabelText('Input type'), 'package')
  fill('Location', '/work/artifact')
  fetch.mockResolvedValueOnce(Response.json(saved))
  await user.click(add)
  expect(fetch).toHaveBeenCalledTimes(2)
  expect(JSON.parse(fetch.mock.lastCall![1].body)).toEqual({
    ...settings, source: '', include: [], exclude: [], targets: [], inspect_tests: false,
    inputs: [{ kind: 'package', location: '/work/artifact', description: '' }],
  })
})

test('editing keeps paths fixed, enforces limits, and retains the draft after a failed save', async () => {
  const { fetch, user, selectProduct } = show(saved)
  expect(screen.getByLabelText(/^Source checkout/).hasAttribute('readonly')).toBe(true)
  expect(screen.getByLabelText(/^Test repository/).hasAttribute('readonly')).toBe(true)
  const save = screen.getByRole('button', { name: 'Save changes' })
  fill('Parallel runners', '33')
  await user.click(save)
  expect(fetch).toHaveBeenCalledTimes(1)
  fill('Parallel runners', '4')
  fetch.mockResolvedValueOnce(Response.json({ error: 'Target unavailable' }, { status: 409 }))
  await user.click(save)
  expect(screen.getByRole('alert').textContent).toContain('Target unavailable')
  expect(selectProduct).not.toHaveBeenCalled()
  const [url, request] = fetch.mock.lastCall!
  expect([url, request.method]).toEqual(['/api/projects/service', 'PUT'])
  expect(JSON.parse(request.body)).toEqual({ ...settings, budget: { ...settings.budget, parallel: 4 } })
  expect((screen.getByLabelText('Parallel runners') as HTMLInputElement).value).toBe('4')
})
