import { expect, it } from 'vitest'
import type { SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { attachResults } from './projection'
import { pageView } from './product'
import { changes, rowKey, setIntent, sheetResults, tally } from './sheet'

const run = preparedRun()
const definition = run.plan.definition
const facts = attachResults(run.plan.obligations, run.assessment.cells)
const action = 'action:read',
  behavior = 'behavior:denied'
const matrix: SpecMatrix = {
  key: 'key',
  name: 'Reader',
  description: '',
  columns: [behavior],
  dimensions: ['mode'],
  values: {},
  variants: [
    { config: { mode: 'safe' }, cells: { [behavior]: 'required' } },
    { config: { mode: 'free' }, cells: { [behavior]: 'off' } },
    { config: { mode: 'no' }, cells: { [behavior]: 'not_applicable' } },
    { config: { mode: 'other' }, cells: {} },
  ],
}
const area = { rows: [0, 1, 2, 3], columns: [behavior] }

it('shows only the assertions explicitly mapped to a product operation', () => {
  const page = pageView(
    { ...matrix, product: { default: 'required' }, variants: [], columns: [action] },
    {
      revision: 1,
      matrix: matrix.key,
      offset: 0,
      total: 1,
      columns: [action],
      totals: { rows: 1, required: 1, off: 0, undecided: 0, not_applicable: 0 },
      rows: [
        {
          config: facts[0].config,
          cells: {
            [action]: { intent: 'required', expected: { text: 'Ask', behaviors: ['ask'] } },
          },
        },
      ],
    },
  )
  const current = (items: typeof facts) =>
    sheetResults(definition, page, items, true).get(0)?.get(action)
  expect(current(facts)).toBeUndefined()
  expect(current([{ ...facts[0], behavior: 'ask' }])).toBeDefined()
  page.page!.rows[0].cells[action].expected = { text: 'Ask' }
  expect(current(facts)).toBeUndefined()
  expect(
    current([{ ...facts[0], behavior: '', disposition: 'unspecified', result: undefined }])?.gap,
  ).toBe(true)
})

it('counts a sparse grid and refuses a bulk edit larger than the definition budget', () => {
  const columns = Array.from({ length: 4096 }, (_, i) => 'behavior:item-' + i)
  const variants = Array.from({ length: 4096 }, (_, i) => ({
    config: { mode: String(i) },
    cells: {},
  }))
  const large = { ...matrix, columns, variants }
  const scope = { columns, rows: variants.map((_, i) => i) }
  expect(tally(large, scope).undecided).toBe(16_777_216)
  expect(() => setIntent(large, scope, 'required')).toThrow('4 MiB')
  const single = setIntent(large, { rows: [200], columns: [columns[40]] }, 'required')
  expect(changes(large, single)).toEqual({ added: 1, removed: 0, changed: 1 })
  expect(tally(single, scope)).toMatchObject({ required: 1, mixed: true, undecided: 16_777_215 })
})

it('separates requirements backed by idle implementations from actual missing cases', () => {
  const missing = { ...facts[0], disposition: 'missing' as const, result: undefined }
  const paused = {
    ...definition,
    cases: definition.cases.map((test) => ({ ...test, disabled: true })),
  }
  expect(sheetResults(paused, matrix, [missing], false).get(0)?.get(behavior)).toMatchObject({
    disabled: true,
    gap: false,
    detail: '1 with disabled cases',
  })
  expect(
    sheetResults({ ...paused, cases: [] }, matrix, [missing], false)
      .get(0)
      ?.get(behavior)?.gap,
  ).toBe(true)
})

it('edits the filtered scope and counts only the net decisions, leaving N/A alone', () => {
  expect(tally(matrix, area)).toEqual({
    total: 3,
    required: 1,
    off: 1,
    undecided: 1,
    skipped: 1,
    mixed: true,
    checked: false,
  })
  const selected = setIntent(matrix, area, 'required')
  expect(tally(selected, area)).toMatchObject({ checked: true, mixed: false, skipped: 1 })
  expect(changes(matrix, selected)).toEqual({ changed: 2, added: 2, removed: 0 })
  const undone = setIntent(setIntent(selected, { ...area, rows: [1] }, 'off'), {
    ...area,
    rows: [3],
  })
  expect(changes(matrix, undone).changed).toBe(0)
  const empty = setIntent(matrix, { ...area, rows: [0, 2] }, 'off')
  expect(changes(matrix, empty)).toEqual({ changed: 1, added: 0, removed: 1 })
  expect(empty.variants[2].cells[behavior]).toBe('not_applicable')
  expect(setIntent(matrix, { ...area, rows: [2] }, 'off', true).variants[2].cells[behavior]).toBe(
    'off',
  )
  expect(matrix.variants[0].cells[behavior]).toBe('required')
})

it('isolates overlapping sheets, partial configurations and unticked decisions', () => {
  expect(rowKey(['role', 'key'], { key: '1', role: '2' })).toBe(
    rowKey(['role', 'key'], { role: '2', key: '1' }),
  )
  const mixed = [
    ...facts,
    ...['free', 'no', 'other'].map((mode) => ({ ...facts[0], config: { mode } })),
    { ...facts[0], config: { mode: 'safe', os: 'linux' } },
    { ...facts[0], config: { key: 'safe' } },
  ]
  const records = sheetResults(definition, matrix, mixed, true)
  expect([...records.keys()]).toEqual([0])
  expect(records.get(0)?.get(behavior)).toEqual({
    active: false,
    detail: '1 pass',
    light: 'pass',
    gap: false,
  })
  expect(
    sheetResults(definition, matrix, mixed, false).get(0)?.get(behavior)?.light,
  ).toBeUndefined()
})

it('displays assertion terminology for historical results without rewriting evidence', () => {
  const result = { ...run.assessment.cells[0], reason: 'Missing or conflicting planned checks' }
  const record = sheetResults(definition, matrix, [{ ...facts[0], result }], true)
  expect(record.get(0)?.get(behavior)?.detail).toContain(
    'Missing or conflicting planned assertions',
  )
  expect(result.reason).toBe('Missing or conflicting planned checks')
})

it('keeps grouping honest about blockers, running checks, failures and rule gaps', () => {
  const group: SpecMatrix = {
    ...matrix,
    columns: [action],
    variants: [{ config: { mode: 'safe' }, cells: { [action]: 'required' } }],
  }
  function light(verdict: 'fail' | 'blocked' | 'running' | 'not_run') {
    const next = { ...facts[0], result: { ...facts[0].result!, verdict, active: true } }
    if (verdict !== 'running' && verdict !== 'fail') next.result.active = false
    return sheetResults(definition, group, [...facts, next], true)
      .get(0)
      ?.get(action)
  }
  expect(light('blocked')?.light).toBe('partial')
  expect(light('not_run')?.light).toBe('partial')
  expect(light('running')?.light).toBe('running')
  expect(light('fail')).toMatchObject({ light: 'fail', active: true })
  const unmatched = {
    ...definition,
    behaviors: [{ ...definition.behaviors[0], when: { mode: ['other'] } }],
  }
  expect(sheetResults(unmatched, group, facts, true).size).toBe(0)
  const gap = { ...facts[0], disposition: 'unspecified' as const, result: undefined }
  expect(sheetResults(unmatched, matrix, [gap], false).get(0)?.get(behavior)?.gap).toBe(true)
  expect(
    sheetResults(unmatched, group, [{ ...gap, behavior: '' }], true)
      .get(0)
      ?.get(action),
  ).toMatchObject({ gap: true, light: undefined })
})
