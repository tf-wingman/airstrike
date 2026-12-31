// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { act, cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api, ApiError } from '../api'
import type { Product } from '../types'
import { Suites } from './index'
import type { CaseRecord, Tree } from './records'
import type { LinkReview } from './obligations'

const record: CaseRecord = {
  id: 'rename', schema_version: 1, revision: 3, suite_id: 'files', title: 'Rename a file',
  method: 'example', implementation: 'cli', obligation_ids: ['deny'], failure_check: 'saved',
  variants: [{ id: 'viewer' }],
  steps: [{
    id: 'read', action: 'Read', checks: [
      { id: 'saved', observed: 'Name', comparison: 'eq', evidence: 'Read' },
      { id: 'reply', observed: 'Reply', comparison: 'eq', evidence: 'Response' }
    ]
  }]
}
const tree: Tree = {
  head: 'abc', revision: 'abc', cases: [record], suites: [], procedures: [], bindings: [], profiles: [],
  diagnostics: {}, accepted: {}, files: [], link_issues: { rename: 'The behavior changed.' }
}
const review: LinkReview = {
  case_id: 'rename', case_revision: 3, revision: 'abc', reason: 'The behavior changed.', verified: false,
  selected: [{
    id: 'deny', actor: 'Viewer', variant: '', required: true, method: 'example', implementation: 'cli',
    initial_state: 'A file', event: 'Rename', observation: 'Saved name', expected: 'No change', prohibited: 'Rename'
  }],
  links: [{ obligation_id: 'deny', variant_ids: ['viewer'], check_ids: ['saved'] }]
}

function start(data = review, snapshot = tree) {
  const params = { action: 'links', case_id: record.id, variant: 'viewer', revision: 'abc' }
  const navigate = vi.fn()
  const setContext = vi.fn()
  const refresh = vi.fn()
  const get = vi.spyOn(api, 'get').mockImplementation(async path => {
    if (path.includes('/tree?')) return snapshot
    if (path.includes('/links?')) return data
    return [{ variant: { id: 'viewer' }, steps: [{ checks: [
      { ...record.steps![0].checks![0], expected: null }, { ...record.steps![0].checks![1], expected: 403 }
    ] }], unresolved: [] }]
  })
  const props = { params, refresh, navigate, setContext, product: { id: 'p' } as Product, refreshKey: 0 }
  render(<Suites {...props}/>)
  return { ...props, get, user: userEvent.setup() }
}

afterEach(() => { cleanup(); vi.restoreAllMocks() })

it('distinguishes the same action across variants and keeps both link choices', async () => {
  const selected = ['viewer', 'guest'].map(variant => ({ ...review.selected[0], id: variant, variant }))
  const links = selected.map(row => ({ ...review.links[0], obligation_id: row.id, variant_ids: [row.id] }))
  const cases = [{ ...record, variants: selected.map(({ id }) => ({ id })), obligation_ids: ['viewer', 'guest'] }]
  start({ ...review, selected, links }, { ...tree, cases })
  const choices = await screen.findAllByRole('button', { name: 'Use these IDs' })
  expect(choices).toHaveLength(2)
  for (const { variant } of selected) {
    expect(screen.getByText(`Rename · ${variant} · Saved name · Review required`).tagName).toBe('SUMMARY')
  }
  act(() => choices.forEach(button => button.click()))
  expect(screen.getByRole('button', { name: 'Confirm links' }).hasAttribute('disabled')).toBe(false)
})

it('requires explicit re-selection and saves only the exact links against the reviewed snapshot', async () => {
  const post = vi.spyOn(api, 'post').mockResolvedValue({ ...review, verified: true, revision: 'def' })
  const { get, user, navigate, setContext } = start()
  const submit = await screen.findByRole('button', { name: 'Confirm links' })
  expect(submit.hasAttribute('disabled')).toBe(true)
  expect(screen.getByText('No change')).toBeTruthy()
  expect(screen.queryByRole('table')).toBeNull()
  expect(get.mock.calls.some(([path]) => path.endsWith('/links?case_id=rename&revision=abc'))).toBe(true)
  await user.click(screen.getByRole('button', { name: 'Use these IDs' }))
  const selected = within(screen.getByRole('table', { name: 'Selected expectations for deny' }))
  expect(selected.getByText('null').closest('td')?.textContent).toContain('Name equals null')
  expect(selected.queryByText('403')).toBeNull()
  expect(post).not.toHaveBeenCalled()
  expect(setContext).toHaveBeenLastCalledWith(expect.objectContaining({ dirty: true, revision: 'abc' }))
  await user.click(submit)
  expect(post).toHaveBeenCalledExactlyOnceWith('/api/projects/p/links', {
    base: 'abc', case_id: 'rename', revision: 3, links: review.links, reason: ''
  })
  expect(navigate).toHaveBeenCalledWith('suites', {
    case_id: 'rename', variant: 'viewer', action: 'links', revision: 'def'
  })
})

it('shows broken links and keeps their replacements after a conflict', async () => {
  const post = vi.spyOn(api, 'post').mockRejectedValue(new ApiError(409, 'Newer revision'))
  const { user } = start({ ...review, links: [{ obligation_id: 'deny', variant_ids: ['past'], check_ids: ['gone'] }] })
  expect(await screen.findByText(/Variant past, Check gone/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Use these IDs' })).toBeNull()
  await user.click(screen.getByRole('checkbox', { name: 'viewer' }))
  await user.click(screen.getByRole('checkbox', { name: /reply/ }))
  await user.click(screen.getByRole('button', { name: 'Confirm links' }))
  expect((await screen.findByRole('alert')).textContent).toContain('Newer revision')
  expect(screen.getByText('403')).toBeTruthy()
  expect(post.mock.calls[0][1]).toMatchObject({ links: [{ obligation_id: 'deny', variant_ids: ['viewer'], check_ids: ['reply'] }] })
  expect(screen.getByRole('button', { name: 'Open latest case' })).toBeTruthy()
})

it('displays verified historical links read-only', async () => {
  start({ ...review, reason: '', verified: true }, { ...tree, head: 'later', link_issues: {} })
  expect(await screen.findByText(/Verified links/)).toBeTruthy()
  expect(await screen.findByText('null')).toBeTruthy()
  expect(screen.queryByRole('button', { name: /Edit links|Confirm links/ })).toBeNull()
})

it('shows competing cases even when this case has verified local links', async () => {
  const { user, navigate } = start({ ...review, reason: '', verified: true },
    { ...tree, link_issues: { rename: 'More than one case claims deny.' } })
  expect(await screen.findByText(/More than one case/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Review the affected cases' }))
  expect(navigate).toHaveBeenCalledWith('plan', { view: 'scope', revision: 'abc' })
})

it('directs the reviewer to repair missing obligation references in the case editor', async () => {
  const { user, navigate } = start({ ...review, selected: [] })
  expect(await screen.findByText(/Outside the selected scope/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Edit case' }))
  expect(navigate).toHaveBeenCalledWith('suites', expect.objectContaining({
    case_id: 'rename', revision: 'abc', variant: 'viewer', action: 'edit'
  }))
})
