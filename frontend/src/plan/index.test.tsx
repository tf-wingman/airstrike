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

it('labels the previous scope during reassessment and leaves pinned reviews alone', async () => {
  const props = page({ view: 'scope' })
  const scope = {
    obligations: [], selected: [], required_obligations: [], gaps: [],
    budget: { max_cases: 4, runner_secs: 864000, estimated_secs: 427940, unpriced: 20 },
  }
  const get = vi.spyOn(api, 'get').mockImplementation(async path => path.endsWith('/workflows')
    ? [flow] : path.includes('/tree') ? { revision: 'pinned', cases: [] } : { ...plan, scope })
  const { rerender } = render(<Plan {...props} />)
  expect(await screen.findByText(/previous scope and budget/)).toBeTruthy()
  expect(screen.getByText(/240 h of runner time/)).toBeTruthy()
  expect(screen.getByText(/118 h 52 min 20 s total runner time · 20 without a time estimate/)).toBeTruthy()
  await userEvent.click(screen.getByRole('button', { name: 'View workflow' }))
  expect(props.navigate).toHaveBeenCalledWith('plan', { view: 'assessment' })
  get.mockClear()
  rerender(<Plan {...props} params={{ view: 'scope', revision: 'pinned' }} />)
  expect(await screen.findByText(/240 h of runner time/)).toBeTruthy()
  expect(screen.queryByText(/previous scope and budget/)).toBeNull()
  expect(get.mock.calls.some(([url]) => url.endsWith('/workflows'))).toBe(false)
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

it('opens stale procedure pins and unresolved cases separately at the reviewed revision', async () => {
  const user = userEvent.setup()
  const props = page({ view: 'gaps' })
  const stale = 'Step 2 pins save revision 1. Current revision is 2.'
  const missing = 'procedures/invalid.json: Missing source case.'
  vi.spyOn(api, 'get').mockImplementation(async path => path.includes('/tree') ? {
    revision: 'pinned', cases: [{ id: 'save' }], profiles: [], bindings: [], issues: [stale, missing, 'Unrelated'],
    journey_sources: { 'journey.sha256.abc': 'edit-document' },
    diagnostics: {
      'journey.sha256.abc': [{ message: stale }], 'journey.invalid': [{ message: missing }],
      save: [{ message: 'Expected value is missing.' }],
    },
  } : plan)
  render(<Plan {...props} />)
  expect(await screen.findByText('Procedures that cannot run · 2')).toBeTruthy()
  expect(screen.getByText('Cases with unresolved specifications · 1')).toBeTruthy()
  expect(screen.getByText(stale)).toBeTruthy()
  expect(screen.getByText(missing)).toBeTruthy()
  expect(screen.queryByRole('button', { name: /invalid/ })).toBeNull()
  expect(screen.getByText('Test repository · 1')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'edit-document' }))
  expect(props.navigate).toHaveBeenCalledWith('suites', { procedure: 'edit-document', revision: 'pinned' })
  await user.click(screen.getByRole('button', { name: 'save' }))
  expect(props.navigate).toHaveBeenCalledWith('suites', { case_id: 'save', revision: 'pinned' })
})

it('keeps unverified links visible until a case verifies the obligation at this revision', async () => {
  const user = userEvent.setup()
  const props = page({ view: 'gaps' })
  const scope = { obligations: [], required_obligations: ['missing', 'edited', 'covered'], gaps: [] }
  vi.spyOn(api, 'get').mockImplementation(async path => path.includes('/tree') ? {
    revision: 'pinned', profiles: [], bindings: [], diagnostics: {},
    cases: [{ id: 'draft', obligation_ids: ['edited', 'covered'] }, { id: 'valid', obligation_ids: ['covered'] }],
    verified_obligations: { valid: ['covered'] }, link_issues: { draft: 'The expected effect changed.' },
  } : { ...plan, scope })
  render(<Plan {...props} />)
  expect(await screen.findByText('Required behaviors without a case · 1')).toBeTruthy()
  expect(screen.getByText('missing')).toBeTruthy()
  expect(screen.getByText('Required behaviors with unverified check links · 1')).toBeTruthy()
  expect(screen.queryByText('covered')).toBeNull()
  expect(screen.getByText(/The expected effect changed/)).toBeTruthy()
  await user.click(screen.getByText('edited'))
  expect(props.navigate).toHaveBeenCalledWith('plan', { view: 'scope', object_id: 'edited', revision: 'pinned' })
  await user.click(screen.getByText('draft'))
  expect(props.navigate).toHaveBeenCalledWith('suites', { case_id: 'draft', action: 'links', revision: 'pinned' })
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
