// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import type { Params, Product } from '../types'
import type { Tree } from './records'
import { Suites } from './index'

const tree: Tree = {
  head: 'latest', revision: 'old', cases: [{
    id: 'write', title: 'Write a name', revision: 3, schema_version: 1, suite_id: 'files', variants: [{ id: 'viewer' }]
  }], suites: [], procedures: [], bindings: [], profiles: [], diagnostics: {}, accepted: {}, files: []
}
const page = {
  product: { id: 'product' } as Product, params: { case_id: 'write', revision: 'old' },
  navigate: vi.fn(), setContext: vi.fn(), refresh: vi.fn(), refreshKey: 0
}
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks() })

it('opens the latest case at the variant and check selected in the historical sheet', async () => {
  const user = userEvent.setup()
  const variants = [{ id: 'editor' }, { id: 'viewer' }]
  const steps = [{ id: 'request', action: 'Rename', checks: [
    { id: 'reply', observed: 'Status', comparison: 'eq', evidence: 'Reply' },
  ] }]
  vi.spyOn(api, 'get').mockImplementation(async path => {
    if (path.includes('/assets?')) return { revision: 'old' }
    if (path.includes('/tree')) return { ...tree, cases: [{ ...tree.cases[0], variants, steps }] }
    return variants.map(variant => ({ variant, steps, unresolved: [] }))
  })
  render(<Suites {...page} params={{ ...page.params, case_revision: '3', variant: 'editor' }}/>)
  await user.click(await screen.findByRole('button', { name: 'viewer' }))
  await user.click(screen.getByRole('button', { name: 'reply' }))
  await user.click(screen.getByRole('button', { name: 'Open latest' }))
  expect(page.navigate).toHaveBeenCalledWith('suites', {
    case_id: 'write', suite: 'files', variant: 'viewer', step_id: 'request', check_id: 'reply',
  })
})

it('requires a direct user confirmation to accept the exact historical design', async () => {
  const user = userEvent.setup()
  vi.spyOn(api, 'get').mockImplementation(async path => path.includes('/tree') ? tree :
    [{ variant: { id: 'viewer' }, steps: [], unresolved: [] }])
  const post = vi.spyOn(api, 'post').mockResolvedValue({})
  render(<Suites {...page}/>)
  await user.click(await screen.findByRole('button', { name: 'Accept revision 3' }))
  expect(post).not.toHaveBeenCalled()
  await user.keyboard('{Escape}')
  expect(document.activeElement?.textContent).toBe('Accept revision 3')
  await user.click(screen.getByRole('button', { name: 'Accept revision 3' }))
  await user.click(screen.getByRole('button', { name: 'Confirm acceptance' }))
  expect(post).toHaveBeenCalledExactlyOnceWith('/api/projects/product/acceptance', {
    base: 'old', case_id: 'write', revision: 3, reason: ''
  })
  expect(page.refresh).toHaveBeenCalledOnce()
  expect(page.navigate).not.toHaveBeenCalled()
})

it('uses a pinned numeric case revision and withholds acceptance while expectations are missing', async () => {
  const query = vi.spyOn(api, 'get').mockImplementation(async path => {
    if (path.includes('/assets?')) return { revision: 'old' }
    if (path.includes('/tree')) return {
      ...tree, diagnostics: { write: [{ path: 'variant.viewer.saved', message: 'Missing result', blocking: false }] }
    }
    return [{ variant: { id: 'viewer' }, steps: [], unresolved: ['saved'] }]
  })
  render(<Suites {...page} params={{ case_id: 'write', case_revision: '3', revision: 'latest' }}/>)
  expect(await screen.findByText('Missing result', { exact: false })).toBeTruthy()
  expect(screen.queryByRole('button', { name: /Accept revision/ })).toBeNull()
  expect(query.mock.calls.map(call => call[0])).toContain('/api/projects/product/tree?revision=old')
  expect(page.setContext).toHaveBeenLastCalledWith(expect.objectContaining({
    case_id: 'write', suite: 'files', variant: 'viewer', draft: true, revision: 'old'
  }))
})

const routes: Params[] = [{ procedure: 'journey' }, { case_id: 'linked' }]
it.each(routes)('opens the source procedure from %j without crediting the linked case', async params => {
  const user = userEvent.setup()
  const procedure = {
    schema_version: 1, id: 'journey', revision: 1, title: 'Save and read', steps: [],
    interface: 'Browser', outcome: 'Saved', cleanup: 'Delete', setup: 'Open'
  }
  const journey = { ...tree.cases[0], id: 'linked', revision: 1, variants: [{ id: 'default' }] }
  vi.spyOn(api, 'get').mockImplementation(async path => path.includes('/tree') ? {
    ...tree, revision: 'latest', procedures: [procedure], journeys: [journey], journey_sources: { linked: 'journey' }
  } : [])
  const post = vi.spyOn(api, 'post')
  render(<Suites {...page} params={params}/>)
  await user.click(await screen.findByRole('button', { name: 'Set up run' }))
  expect(page.setContext).toHaveBeenLastCalledWith({
    object_id: 'journey', revision: 'latest', filters: { view: 'procedures' }
  })
  expect(page.navigate).toHaveBeenCalledWith('runs', {
    action: 'new', case_id: 'linked', variant: 'default', revision: 'latest'
  })
  expect(post).not.toHaveBeenCalled()
  expect(screen.queryByRole('button', { name: /Accept revision/ })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Implementation and runs' }))
  expect(await screen.findByText('No recorded results for revision 1.')).toBeTruthy()
})

it('sends the active suite search and its exact revision to chat', async () => {
  const suite = {
    schema_version: 1, id: 'files', revision: 2, title: 'Files',
    purpose: 'Edit files', setup: 'Open a document', boundary: 'App', case_ids: ['write']
  }
  vi.spyOn(api, 'get').mockResolvedValue({ ...tree, suites: [suite] })
  render(<Suites {...page} params={{ suite: 'files' }}/>)
  await userEvent.type(await screen.findByRole('searchbox'), 'write')
  expect(page.setContext).toHaveBeenLastCalledWith({
    suite: 'files', object_id: 'files', revision: 'old', filters: { view: 'suites', search: 'write' }
  })
})

it('shows a stale source pin directly on a procedure and withholds execution', async () => {
  const procedure = {
    schema_version: 1, id: 'save', revision: 2, title: 'Save and read', steps: [],
    interface: 'Browser', outcome: 'Saved', cleanup: 'Delete', setup: 'Open'
  }
  const id = 'journey.sha256.pinned'
  const issue = { path: 'steps', message: 'Step 1 pins write revision 1. Current revision is 3.', blocking: false }
  vi.spyOn(api, 'get').mockImplementation(async path => path.includes('/tree') ? {
    ...tree, revision: 'latest', procedures: [procedure], journey_sources: { [id]: 'save' },
    diagnostics: { [id]: [issue] }
  } : [])
  render(<Suites {...page} params={{ case_id: id }}/>)
  expect(await screen.findByText(issue.message)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Set up run' })).toBeNull()
  expect(screen.getByRole('button', { name: 'Edit procedure' })).toBeTruthy()
})
