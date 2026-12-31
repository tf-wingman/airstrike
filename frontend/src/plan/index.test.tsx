// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import type { PageProps } from '../types'
import { Plan } from './index'
import { product, flow } from './test/fixture'

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

function page(params = {}): PageProps {
  return { product, params, refreshKey: 0, navigate: vi.fn(), refresh: vi.fn(), setContext: vi.fn() }
}

const plan = {
  revision: 'pinned', existing: null, inventory: null, maintenance: null, scope: null,
  assessment: {
    source_revision: 'base', summary: 'Editor', operations: [], gaps: [],
    answers: [{ question_id: 'P1', subject: 'product', answer: 'Save', status: 'supported', evidence: [], unresolved: '' }],
  },
}

it('does not start an assessment or run when opening a product', async () => {
  const post = vi.spyOn(api, 'post').mockResolvedValue(undefined)
  vi.spyOn(api, 'get').mockImplementation(async path => path === '/api/profile' ? { workflow: {} } : [])
  render(<Plan {...page()} />)
  expect(await screen.findByRole('button', { name: 'Start assessment' })).toBeTruthy()
  expect(post).not.toHaveBeenCalled()
})

it('preserves the assessment choice, record and test revision across views and Coordinator context', async () => {
  const user = userEvent.setup()
  const props = page({ view: 'answers', object_id: 'P1/product', workflow: 'first', revision: 'pinned' })
  const get = vi.spyOn(api, 'get').mockResolvedValue(plan)
  render(<Plan {...props} />)
  await user.click(await screen.findByText('P1'))
  expect(get).toHaveBeenCalledWith('/api/projects/docs/plan?revision=pinned', expect.any(AbortSignal))
  expect(props.setContext).toHaveBeenCalledWith(expect.objectContaining({
    revision: 'pinned', filters: { view: 'answers' }, object_id: 'P1/product',
  }))
  expect(props.navigate).toHaveBeenCalledWith('plan', {
    view: 'questions', object_id: 'P1', workflow: 'first', revision: 'pinned',
  })
})

it('never attributes unpinned case data to the visible plan revision', async () => {
  const get = vi.spyOn(api, 'get').mockImplementation(async path =>
    path.includes('/tree') ? { revision: 'other', cases: [], diagnostics: {} } : plan)
  render(<Plan {...page({ view: 'gaps' })} />)
  expect((await screen.findByRole('alert')).textContent).toContain('different revision')
  expect(get).toHaveBeenCalledWith('/api/projects/docs/tree?revision=pinned', expect.any(AbortSignal))
  expect(screen.getByText(/comparison is partial/)).toBeTruthy()
})

it('keeps the last field for chat until a different record receives focus', async () => {
  const user = userEvent.setup()
  const props = page({ view: 'answers' })
  vi.spyOn(api, 'get').mockResolvedValue(plan)
  render(<><Plan {...props} /><button>Coordinator</button></>)
  await user.click(await screen.findByRole('searchbox'))
  await user.click(screen.getByText('Coordinator'))
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({
    focused_field: 'Search Assessment answers',
  }))
  await user.click(screen.getByText('P1 · product'))
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({ focused_field: undefined }))
})

it('refreshes an active workflow and stops polling once the stage requests approval', async () => {
  const get = vi.spyOn(api, 'get').mockImplementation(async path => {
    if (path === '/api/profile') return { workflow: {} }
    return get.mock.calls.filter(([url]) => url.endsWith('workflows')).length === 1
      ? [{ ...flow, status: 'running', head: product.head }]
      : [{ ...flow, head: product.head }]
  })
  render(<Plan {...page()} />)
  await waitFor(() => expect(screen.getByText(/Assessment · running/)).toBeTruthy())
  await waitFor(() => expect(screen.getByText(/Assessment · waiting/)).toBeTruthy(), { timeout: 4000 })
  expect(get.mock.calls.filter(([url]) => url.endsWith('workflows'))).toHaveLength(2)
})

it('retains the original assessment revision when following a historical workflow', async () => {
  const user = userEvent.setup()
  const props = page({ workflow: 'first' })
  vi.spyOn(api, 'get').mockImplementation(async path =>
    path === '/api/profile' ? { workflow: {} } : [{ ...flow, id: 'latest', head: product.head }, flow])
  render(<Plan {...props} />)
  await user.click(await screen.findByText('Product behavior'))
  expect(props.navigate).toHaveBeenCalledWith('plan', { workflow: 'first', view: 'operations', revision: 'saved' })
  expect(screen.queryByText('Approve and start')).toBeNull()
})
