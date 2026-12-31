// @vitest-environment jsdom
import { expect, it, vi } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import type { CaseRecord, Tree } from './records'
import { CaseLinks } from './CaseLinks'

it('links exact attempts and shows missing bindings even when a run passed', async () => {
  const user = userEvent.setup()
  const record: CaseRecord = {
    id: 'edit', title: 'Edit', suite_id: 'write', schema_version: 1, revision: 4,
    variants: [{ id: 'owner' }],
    steps: [{ id: 'step', action: 'Commit', checks: [
      { id: 'saved', observed: 'Name', comparison: 'eq', evidence: 'File' }
    ] }]
  }
  const tree: Tree = {
    head: 'new', revision: 'old', suites: [], procedures: [], cases: [record],
    accepted: {}, diagnostics: {}, profiles: [], bindings: [], files: []
  }
  const result = {
    case_id: 'edit', revision: 4, variant_id: 'owner', target: 'local', outcome: 'passed',
    test_revision: 'compatible', matches_design: true, run_id: 'run-12', created_at: '2026-01-01T12:00:00Z', attempt: 2
  }
  const query = vi.spyOn(api, 'get').mockResolvedValue([
    result, { ...result, revision: 2, outcome: 'failed' },
    { ...result, run_id: 'run-13', target: '', attempt: 0, outcome: 'blocked', created_at: '2025-12-30T12:00:00Z' },
    { ...result, run_id: 'run-14', target: 'changed-setup', matches_design: false, created_at: '2024-08-01T12:00:00Z' }
  ])
  const navigate = vi.fn()
  const view = render(<CaseLinks record={record} tree={tree} endpoint="/api/projects/p" navigate={navigate} refreshKey={0}/>)
  const matching = within(await screen.findByRole('table', { name: 'Latest results' }))
  expect(matching.getByText('Passed')).toBeTruthy()
  expect(matching.queryByText('changed-setup')).toBeNull()
  const previous = within(screen.getByRole('table', { name: 'Results without a matching design' }))
  expect(previous.getByText('changed-setup')).toBeTruthy()
  expect(previous.getByText('Passed')).toBeTruthy()
  expect(screen.getByText('Blocked').getAttribute('data-state')).toBe('blocked')
  expect(query.mock.calls[0][0]).toBe('/api/projects/p/case-results?case_id=edit&revision=4&test_revision=old')
  expect(screen.queryByText('Failed')).toBeNull()
  expect(screen.getByText('Unlinked checks · saved')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: /2026/ }))
  expect(navigate).toHaveBeenCalledWith('runs', {
    run: 'run-12', case_id: 'edit', variant: 'owner', target: 'local', attempt: '2'
  })
  await user.click(screen.getByRole('button', { name: /2025/ }))
  expect(navigate).toHaveBeenLastCalledWith('runs', {
    run: 'run-13', case_id: 'edit', variant: 'owner', target: ''
  })
  view.unmount()
  query.mockRestore()
})
