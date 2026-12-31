import { expect, it } from 'vitest'
import { implementation, isAccepted, sourcePath, suiteCases } from './records'
import type { CaseRecord, Suite, Tree } from './records'

const suite: Suite = {
  schema_version: 1, id: 'write', title: 'Write', revision: 3,
  purpose: 'Record a title', boundary: 'CLI', setup: 'Open a file', case_ids: ['rename', 'clear']
}
const record: CaseRecord = {
  schema_version: 1, revision: 2, id: 'rename', title: 'Rename', suite_id: suite.id,
  variants: [{ id: 'owner' }, { id: 'viewer' }],
  steps: [{ id: 'write', action: 'Rename', checks: [
    { id: 'exit', observed: 'Exit', comparison: 'eq', evidence: 'Code' },
    { id: 'look', observed: 'Layout', comparison: 'eq', evidence: 'Screenshot', manual_by: 'Designer' }
  ] }]
}

it('counts primary and shared case references once', () => {
  const shared = { ...record, suite_id: 'delete', id: 'clear' }
  const primary = { ...record, id: 'create' }
  expect(suiteCases(suite, [primary, record, shared, { ...shared, id: 'unrelated' }])).toEqual([primary, record, shared])
})

it('keeps acceptance and native bindings specific to each revision and variant', () => {
  const binding = { profile_id: 'valid', case_id: 'rename', revision: 2, variant_id: 'owner', native_id: 'test', check_ids: ['exit'] }
  const tree: Tree = {
    head: 'abc', revision: 'abc', suites: [suite], cases: [record], procedures: [], diagnostics: {}, files: [],
    accepted: { rename: 1 },
    profiles: [{ schema_version: 1, id: 'valid', runner: 'pytest', timeout_secs: 60, args: [], env: {}, targets: [], resources: [], prerequisites: [], depends_on: [], retries: 0 }],
    bindings: [binding, { ...binding, variant_id: 'viewer', revision: 1 }, { ...binding, variant_id: 'viewer', profile_id: 'missing' }]
  }
  expect(isAccepted(record, tree)).toBe(false)
  const links = implementation(record, tree)
  expect(links.total).toBe(2)
  expect(links.linked).toBe(1)
  expect(links.manual).toHaveLength(1)
  expect(links.variants[1].missing.map(c => c.id)).toEqual(['exit'])
})

it('keeps unassigned manual checks out of executable binding counts', () => {
  const tree: Tree = { head: 'abc', revision: 'abc', suites: [], cases: [], procedures: [],
    accepted: {}, profiles: [], bindings: [], diagnostics: {}, files: [] }
  const links = implementation({ ...record, implementation: 'manual' }, tree)
  expect(links.total).toBe(0)
  expect(links.manual.map(c => c.id)).toEqual(['exit', 'look'])
})

it('locates generated source files without assuming a layout for custom profiles', () => {
  const files = new Set(['tests/api.py', 'bindings/case_x.json', 'tests/case_x/lib.rs',
    'tests/case_x/case.spec.js', 'tests/custom/lib.rs', 'tests/case_y/lib.rs'])
  expect(sourcePath(files, 'tests/api.py::test_access')).toBe('tests/api.py')
  expect(sourcePath(files, 'check_access', { id: 'case_x', runner: 'cargo' })).toBe('tests/case_x/lib.rs')
  expect(sourcePath(files, 'page access', { id: 'case_x', runner: 'playwright' })).toBe('tests/case_x/case.spec.js')
  expect(sourcePath(files, 'access', { id: 'custom', runner: 'cargo' })).toBeUndefined()
  expect(sourcePath(files, 'access', { id: 'case_y', runner: 'cargo' })).toBeUndefined()
})
