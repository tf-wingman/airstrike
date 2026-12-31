import { expect, it } from 'vitest'
import type { CaseRecord } from './records'
import { linkChoices, type LinkReview } from './obligations'

const check = { id: 'name', observed: 'Name', comparison: 'eq', evidence: 'Read back' }
const record: CaseRecord = {
  id: 'rename', schema_version: 1, revision: 2, suite_id: 'files', title: 'Rename',
  method: 'example', implementation: 'cli', obligation_ids: ['deny'],
  variants: [{ id: 'viewer' }, { id: 'extra', required: false }],
  steps: [
    { id: 'read', action: 'Read', checks: [check, { ...check, id: 'label', required: false }] },
    { id: 'clean', action: 'Remove', cleanup: true, checks: [{ ...check, id: 'absent' }] }
  ]
}
const review: LinkReview = {
  case_id: record.id, case_revision: 2, revision: 'current', reason: '', verified: false,
  selected: [{
    id: 'deny', actor: 'Viewer', variant: '', required: true, method: 'example', implementation: 'cli',
    initial_state: 'A file', event: 'Rename', observation: 'Saved file name', expected: 'Unchanged', prohibited: ''
  }],
  links: [{ obligation_id: 'deny', variant_ids: ['viewer'], check_ids: ['name'] }]
}

it('keeps unverified links visible without assigning prior credit to a changed behavior', () => {
  const { rows } = linkChoices(record, review)
  expect(rows[0].previous).toEqual(review.links[0])
  expect(rows[0].initial).toEqual({ obligation_id: 'deny', variant_ids: [], check_ids: [] })
  expect(linkChoices(record, { ...review, verified: true }).rows[0].initial).toEqual(review.links[0])
})

it('identifies invalid IDs, optional checks and cleanup separately from removed obligations', () => {
  const { rows, checks, removed } = linkChoices(record, { ...review, links: [
    { obligation_id: 'deny', variant_ids: ['viewer', 'extra', 'past'], check_ids: ['name', 'label', 'absent'] },
    { obligation_id: 'other', variant_ids: ['extra'], check_ids: ['name'] }
  ] })
  expect(rows[0].unavailable).toEqual(['Variant extra', 'Variant past', 'Check label', 'Check absent'])
  expect(checks).toEqual([check])
  expect(removed[0].obligation_id).toBe('other')
  expect(linkChoices(record, { ...review, selected: [] }).rows[0].issue).toContain('Outside the selected scope')
})
