import { expect, it } from 'vitest'
import { parseJson } from '../json'
import { create, edit, kindOf, serialize } from './draft'
import type { CaseRecord } from './records'

const record: CaseRecord = {
  id: 'change', schema_version: 1, title: 'Update', revision: 2, suite_id: 'write',
  rules: { format: '2' }, fixtures: { file: '1.0' }, parameters: { counts: [1, 2] },
  variants: [{ id: 'owner', inputs: { name: 'null', size: null, enabled: false }, expected: { new: 0 } }],
  steps: [{ id: 'write', action: 'Commit', checks: [
    { id: 'new', observed: 'exit', comparison: 'eq', evidence: 'process' },
    { id: 'text', observed: 'text', comparison: 'eq', evidence: 'read', expected: { $input: 'name' } },
    { id: 'original', observed: 'version', comparison: 'eq', evidence: 'read', expected: null }
  ] }]
}

it('preserves typed values, references, missing expectations and IDs through an edit', () => {
  expect(serialize(edit(record))).toEqual(record)
  for (const kind of ['cases', 'suites', 'procedures'] as const) {
    expect(kindOf(serialize(edit(create(kind, 'write'))))).toBe(kind)
  }
})

it('shows exact stored expectations but blocks saving an unsafe number', () => {
  const source = JSON.stringify(record).replace('"expected":null', '"expected":18446744073709551615')
  const draft = edit(parseJson(source, 'response') as CaseRecord)
  if (!('suite_id' in draft)) throw new Error('Expected a case')
  expect(draft.steps[0].checks[2].expected).toBe('18446744073709551615')
  expect(() => serialize(draft)).toThrow(/Check original has a number outside the safe range/)
})

it('prevents invalid JSON, unsafe integers and duplicate input names from overwriting a draft', () => {
  const draft = edit(record)
  if (!('suite_id' in draft)) throw new Error('Expected a case')
  draft.variants[0].inputs.push({ name: 'name', text: '3' })
  expect(() => serialize(draft)).toThrow(/duplicate name/)
  draft.variants[0].inputs.pop()
  draft.steps[0].checks[0].expected = 'unquoted'
  expect(() => serialize(draft)).toThrow(/Check new needs a JSON value/)
  draft.steps[0].checks[0].expected = '9007199254740993'
  expect(() => serialize(draft)).toThrow(/safe range/)
  expect(record.steps?.[0].checks?.[0].expected).toBeUndefined()
})
