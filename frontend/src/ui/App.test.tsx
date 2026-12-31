// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { App } from '../App'
import type { Product } from '../types'

const products: Product[] = ['Viewer', 'Editor'].map((name, index) => ({
  name, id: 'product-' + index, source: '/source/' + name, tests: '/tests/' + name, inputs: [],
  include: [], exclude: [], inspect_tests: true, targets: [], notes: '',
  budget: { max_cases: 100, max_agent_turns: 100, parallel: 2, timeout_secs: 3600, runner_secs: 300, max_bytes: 4096 },
  head: 'tests-' + index, source_revision: 'source-' + index, updated_at: '2026-01-01',
}))

function serve(read: () => Response | Promise<Response> = () => Response.json(products)) {
  const fetch = vi.fn(async (path: string, options: RequestInit) => {
    if (path === '/api/profile') return Response.json({
      user: 'Taylor', theme: 'material-light',
      workflow: { understand: true, inspect: true, scope: true, describe: true, implement: true, maintain: false },
    })
    if (path === '/api/projects') {
      return options.method === 'POST' ? Response.json(products[0]) : read()
    }
    if (path === '/api/targets' || /\/(chat|workflows|runs)$/.test(path)) return Response.json([])
    return Response.json({ error: 'Unknown request' }, { status: 404 })
  })
  vi.stubGlobal('fetch', fetch)
  return fetch
}

beforeEach(() => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }))
})

afterEach(() => {
  cleanup()
  history.replaceState(null, '', '/')
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

test('after registration the saved product opens while its directory refresh is still pending', async () => {
  const user = userEvent.setup()
  const read = vi.fn().mockResolvedValueOnce(Response.json([])).mockReturnValue(new Promise(() => {}))
  const fetch = serve(read)
  const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false)
  render(<App />)
  fireEvent.change(await screen.findByLabelText('Product name'), { target: { value: 'Viewer' } })
  fireEvent.change(screen.getByLabelText(/^Source checkout/), { target: { value: '/source/Viewer' } })
  fireEvent.change(screen.getByLabelText(/^Test repository/), { target: { value: '/tests/Viewer' } })
  await user.click(screen.getByRole('button', { name: 'Add product' }))
  expect(await screen.findByRole('heading', { name: 'Plan' })).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Switch product from Viewer' })).toBeTruthy()
  expect(new URLSearchParams(location.search).get('product')).toBe(products[0].id)
  expect(confirm).not.toHaveBeenCalled()
  expect(fetch.mock.calls.filter(([, options]) => options.method !== 'GET')).toHaveLength(1)
})

test('the Coordinator retains a draft across personal settings and clears it for another product', async () => {
  const user = userEvent.setup()
  const fetch = serve()
  render(<App />)
  await user.click(await screen.findByRole('button', { name: 'Viewer' }))
  await user.click(screen.getByRole('button', { name: 'Coordinator' }))
  await user.type(screen.getByLabelText('Message Coordinator'), 'Unsent request')
  await user.click(screen.getByRole('button', { name: 'My Profile' }))
  await user.click(screen.getByRole('radio', { name: 'Monokai Dark' }))
  await user.click(screen.getByRole('button', { name: 'Runs' }))
  expect(screen.getByDisplayValue('Unsent request')).toBeTruthy()
  expect(document.documentElement.dataset.theme).toBe('monokai-dark')
  await user.click(screen.getByRole('button', { name: 'Switch product from Viewer' }))
  await user.click(screen.getByTitle('/tests/Editor'))
  expect(screen.getByRole('button', { name: 'Switch product from Editor' })).toBeTruthy()
  expect(screen.queryByDisplayValue('Unsent request')).toBeNull()
  expect(fetch).toHaveBeenCalledWith('/api/projects/product-1/chat', expect.objectContaining({ method: 'GET' }))
})

test('a stale product link never selects an unrelated project, even after retry', async () => {
  const user = userEvent.setup()
  history.replaceState(null, '', '/?section=runs&product=missing')
  serve(vi.fn().mockResolvedValueOnce(Response.json({ error: 'Offline' }, { status: 503 }))
    .mockResolvedValueOnce(Response.json(products)))
  render(<App />)
  expect((await screen.findByRole('alert')).textContent).toContain('Offline')
  await user.click(screen.getByRole('button', { name: 'Retry' }))
  expect(await screen.findByRole('heading', { name: 'Product unavailable' })).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'New run' })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'View products' }))
  expect(screen.getByRole('button', { name: 'Editor' })).toBeTruthy()
})

test('a shared case link and its selected check reach the Coordinator at the displayed revision', async () => {
  const user = userEvent.setup()
  history.replaceState(null, '', '/?section=suites&product=product-0&case_id=rename&variant=viewer&revision=older')
  const fetch = serve()
  const fallback = fetch.getMockImplementation()!
  fetch.mockImplementation(async (path, options) => {
    if (path === '/api/projects/product-0/tree?revision=older') return Response.json({
      head: 'latest', revision: 'older', suites: [], accepted: {}, diagnostics: {},
      cases: [{ id: 'rename', suite_id: 'documents', title: 'Rename a file', revision: 2,
        variants: [{ id: 'editor' }, { id: 'viewer' }] }],
    })
    if (path.startsWith('/api/projects/product-0/resolve?')) return Response.json(['editor', 'viewer'].map(id => ({
      variant: { id },
      steps: [{ id: 'rename', action: 'Submit a name', checks: [{
        id: 'rename-reply', observed: 'Reply', comparison: 'eq', expected: id === 'editor' ? 200 : 403,
      }] }], unresolved: [],
    })))
    if (path.endsWith('/chat') && options.method === 'POST') {
      return Response.json({ ...JSON.parse(String(options.body)), status: 'answered', reply: 'Denied.', changes: [] })
    }
    return fallback(path, options)
  })
  render(<App />)
  await user.click(await screen.findByRole('button', { name: 'rename-reply' }))
  expect(screen.getByText('Reply').closest('p')?.textContent).toContain('equals 403')
  await user.click(screen.getByRole('button', { name: 'Coordinator' }))
  await user.type(screen.getByLabelText('Message Coordinator'), 'Explain this reply')
  await user.click(screen.getByRole('button', { name: 'Send' }))
  expect(await screen.findByText('Denied.')).toBeTruthy()
  const resolve = fetch.mock.calls.find(([path]) => path.includes('/resolve?'))
  expect(Object.fromEntries(new URLSearchParams(resolve?.[0].split('?')[1]))).toEqual({
    case_id: 'rename', revision: 'older',
  })
  const writes = fetch.mock.calls.filter(([, options]) => options.method !== 'GET')
  expect(writes).toHaveLength(1)
  expect(writes[0][0]).toBe('/api/projects/product-0/chat')
  expect(JSON.parse(String(writes[0][1].body))).toMatchObject({
    page: 'suites', context: {
      case_id: 'rename', suite: 'documents', variant: 'viewer', revision: 'older', check_id: 'rename-reply',
    },
  })
})
