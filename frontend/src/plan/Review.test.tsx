// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Gaps, Maintenance, type PlanData } from './Review'

afterEach(cleanup)

it('reports incomplete inputs separately from unresolved assessment answers', async () => {
  const user = userEvent.setup()
  const open = vi.fn()
  const data: PlanData = {
    revision: 'snapshot', existing: null, inventory: null, scope: null, maintenance: null,
    assessment: {
      source_revision: 'source', summary: '', gaps: [], operations: [],
      answers: [
        { question_id: 'P2', status: 'unknown', subject: 'product', unresolved: 'Which release?', answer: '', evidence: [] },
        { question_id: 'Q9', status: 'inapplicable', subject: 'product', unresolved: '', answer: '', evidence: [] },
      ],
    },
  }
  render(<Gaps data={data} open={open} openCase={vi.fn()} openProcedure={vi.fn()} reviewLinks={vi.fn()} />)
  expect(screen.getByText(/comparison is partial/)).toBeTruthy()
  expect(screen.queryByText(/Q9/)).toBeNull()
  await user.click(screen.getByText('P2 · product'))
  expect(open).toHaveBeenCalledWith('answers', 'P2/product')
})

it('finds an answer, a required behavior and a hidden note beyond the first page', async () => {
  const user = userEvent.setup()
  const open = vi.fn()
  const ids = Array.from({ length: 1083 }, (_, i) => 'obl_' + i)
  const data: PlanData = {
    revision: 'snapshot', existing: null, inventory: null, maintenance: null,
    scope: {
      source_revision: 'base', test_revision: 'tests', catalog_version: 1, gaps: [],
      budget: { max_cases: 100, runner_secs: 100, estimated_secs: 0, unpriced: 0 },
      obligations: ids.map(id => ({
        id, operation_id: 'save', surface_ids: [], suite: 'Documents', actor: 'Editor', variant: id,
        initial_state: 'Draft', event: 'Save', observation: 'Read', expected: 'Saved', prohibited: '',
        risk: 'Data loss', boundary: 'Service', method: 'example', implementation: 'service',
        observations: ['saved'], purpose: 'release', evidence: [], existing_tests: [], decision: 'include',
        required: true, consequence: 5, direct_impact: true, estimate_secs: 1,
        reason: 'Required', activate_when: '', selected: true, selection_reason: 'Fits',
      })),
      selected: ids, required_obligations: ids,
    },
    assessment: {
      source_revision: 'source', summary: '', operations: [],
      gaps: ids.slice(-523).map(id => 'Investigate ' + id),
      answers: ids.slice(-537).map(id => ({
        question_id: 'Q4', status: 'unknown', subject: id, unresolved: 'Which release?', answer: '', evidence: [],
      })),
    },
  }
  const { container } = render(<Gaps data={data} open={open} openCase={vi.fn()} openProcedure={vi.fn()} reviewLinks={vi.fn()}
    tree={{ revision: 'snapshot', head: 'snapshot', diagnostics: {}, profiles: [], cases: [], bindings: [],
      procedures: [], accepted: {}, suites: [], files: [] }}/>)
  expect(container.querySelectorAll('li')).toHaveLength(90)
  await user.click(screen.getByText('Required behaviors without a case · 1083'))
  await user.click(screen.getByRole('button', { name: 'Next Required behaviors without a case' }))
  expect(screen.getByText('Documents · Save · obl_30')).toBeTruthy()
  expect(screen.queryByText('obl_0')).toBeNull()
  const search = screen.getByRole('searchbox', { name: 'Search gaps' })
  await user.type(search, 'OBL_1082')
  expect(screen.getByText('Investigate obl_1082').closest('details')).toBeNull()
  await user.click(screen.getByText('Q4 · obl_1082'))
  expect(open).toHaveBeenCalledWith('answers', 'Q4/obl_1082')
  await user.click(screen.getByText('obl_1082'))
  expect(open).toHaveBeenCalledWith('scope', 'obl_1082')
  await user.type(search, 'x')
  expect(screen.getByText('No matching gaps.')).toBeTruthy()
  await user.clear(search)
  expect(screen.getByText('Unresolved answers · 537')).toBeTruthy()
})

it('distinguishes a review with no changes from an absent review', () => {
  const props = {
    open: vi.fn(), navigate: vi.fn(),
    review: { selected: '', select: vi.fn(), filters: {}, setFilters: vi.fn() },
  }
  const { rerender } = render(<Maintenance {...props} data={null} />)
  expect(screen.getByText('No maintenance proposals saved at this revision.')).toBeTruthy()
  rerender(<Maintenance {...props} data={{ source_revision: 'S', test_revision: 'T', gaps: [], proposals: [] }} />)
  expect(screen.getByText('This review proposed no changes.')).toBeTruthy()
})

it('opens a maintenance proposal at the test revision and variant it examined', async () => {
  const user = userEvent.setup()
  const navigate = vi.fn()
  const data = {
    source_revision: 'source', test_revision: 'saved', gaps: [],
    proposals: [{
      case_id: 'rename', revision: 2, suite_id: 'files', variant_id: 'viewer',
      check_ids: ['state'], operation_ids: [], obligation_ids: [], method: 'example',
      fixtures: ['document'], related_cases: [], action: 'Review fixture', scope: 'Documents', reason: 'Changed path',
    }],
  }
  render(<Maintenance data={data} open={vi.fn()} navigate={navigate}
    review={{ selected: 'rename/2/viewer/state/Review fixture/Changed path', select: vi.fn(), filters: {}, setFilters: vi.fn() }} />)
  await user.click(screen.getByText('rename · r2'))
  expect(navigate).toHaveBeenCalledWith('suites', { case_id: 'rename', variant: 'viewer', revision: 'saved' })
})

it('links the unbound variant without counting assigned manual checks or stale bindings', async () => {
  const user = userEvent.setup()
  const openCase = vi.fn()
  const openProcedure = vi.fn()
  const data: PlanData = {
    revision: 'saved', scope: null, existing: null, inventory: null, maintenance: null, assessment: null,
  }
  render(<Gaps data={data} open={vi.fn()} openCase={openCase} openProcedure={openProcedure} reviewLinks={vi.fn()} tree={{
    revision: 'saved', head: 'saved', issues: [], diagnostics: {}, suites: [], procedures: [], files: [], accepted: {},
    cases: [{
      schema_version: 1, title: 'Save', id: 'save', revision: 3, suite_id: 'docs',
      variants: [{ id: 'viewer' }, { id: 'editor' }],
      steps: [{ id: 'submit', action: 'Save', checks: [
        { id: 'name', observed: 'text', comparison: 'eq', evidence: 'response' },
        { id: 'visual', observed: 'display', comparison: 'eq', evidence: 'review', manual_by: 'reviewer' },
      ] }],
    }],
    journey_sources: { 'journey.edit': 'edit' },
    journeys: [{
      schema_version: 1, title: 'Edit', id: 'journey.edit', revision: 1, suite_id: 'docs',
      variants: [{ id: 'default' }],
      steps: [{ id: '1.submit', action: 'Save', checks: [
        { id: '1.name', observed: 'text', comparison: 'eq', evidence: 'response' },
      ] }],
    }],
    profiles: [{ id: 'test', schema_version: 1, runner: 'pytest', timeout_secs: 1, args: [], env: {},
      targets: [], resources: [], prerequisites: [], depends_on: [], retries: 0 }],
    bindings: [
      { case_id: 'save', revision: 2, profile_id: 'test', variant_id: 'viewer', native_id: 'read', check_ids: ['name'] },
      { case_id: 'save', revision: 3, profile_id: 'test', variant_id: 'editor', native_id: 'write', check_ids: ['name'] },
    ],
  }} />)
  await user.click(screen.getByText('Variants with unlinked automated checks · 2'))
  expect(screen.queryByText(/visual/)).toBeNull()
  await user.click(screen.getByText('save · r3 · viewer'))
  expect(openCase).toHaveBeenCalledWith('save', 'viewer')
  await user.click(screen.getByText('Procedure · edit · r1 · default'))
  expect(openProcedure).toHaveBeenCalledWith('edit')
  expect(openCase).toHaveBeenCalledOnce()
})
