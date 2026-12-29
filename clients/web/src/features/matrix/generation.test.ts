import { expect, it } from 'vitest'
import type { Exclusion, SpecMatrix } from '../../generated'
import { generateVariants, type Fill } from './generation'

const shape: SpecMatrix = {
  key: 'editing',
  name: 'Editing',
  description: '',
  dimensions: ['os', 'role', 'state'],
  values: {},
  columns: ['action:save', 'behavior:reopened'],
  variants: [],
}
const catalog = {
  dimensions: [
    { key: 'os', name: 'Platform', values: ['Linux', 'macOS'] },
    { key: 'role', name: 'Role', values: ['Viewer', 'Editor'] },
    { key: 'state', name: 'Document state', values: ['Active', 'Archived'] },
    { key: 'format', name: 'Format', values: ['pdf', 'rtf', 'txt'] },
  ],
  exclusions: [] as Exclusion[],
}
const saved: SpecMatrix = {
  ...shape,
  variants: [
    {
      config: { os: 'Linux', role: 'Editor', state: 'Active' },
      cells: { 'action:save': 'required', 'behavior:reopened': 'off' },
    },
    {
      config: { role: 'Viewer', os: 'Linux', state: 'Active' },
      cells: { 'action:save': 'not_applicable' },
    },
  ],
}

it('generates only the chosen dimensions and preserves sparse selections, including an empty one', () => {
  const full = generateVariants(shape, catalog, undefined, null, 'undecided')
  expect(full.variants).toHaveLength(8)
  expect(full.variants[0]).toEqual({
    config: { os: 'Linux', role: 'Viewer', state: 'Active' },
    cells: {},
  })
  const rows = saved.variants.map((row) => row.config)
  const reordered = { ...shape, dimensions: [...shape.dimensions].reverse() }
  expect(generateVariants(reordered, catalog, saved, [...rows, ...rows], 'required')).toMatchObject(
    {
      variants: saved.variants,
      added: 0,
      removed: 0,
      conflicts: 0,
    },
  )
  expect(generateVariants(saved, catalog, saved, [], 'required')).toMatchObject({
    variants: [],
    removed: 2,
  })
  const simple = { ...shape, dimensions: [] }
  expect(generateVariants(simple, catalog, undefined, null, 'off').variants).toEqual([
    { config: {}, cells: { 'action:save': 'off', 'behavior:reopened': 'off' } },
  ])
})

it('respects value subsets and exposes invalid combinations separately from run exclusions', () => {
  const scoped = { ...shape, values: { role: ['Viewer'] } }
  const rule = { key: 'archived', when: { state: ['Archived'] }, invalid: true, reason: 'Legacy' }
  const exclusions: Exclusion[] = [
    { key: 'skipped', when: { os: ['macOS'] }, invalid: false, reason: 'Defer' },
    { key: 'other', when: { format: ['pdf'] }, invalid: true, reason: 'Other matrix' },
    rule,
  ]
  const preview = generateVariants(scoped, { ...catalog, exclusions }, saved, null, 'required')
  expect(preview.variants).toEqual([
    saved.variants[1],
    {
      config: { os: 'macOS', role: 'Viewer', state: 'Active' },
      cells: { 'action:save': 'required', 'behavior:reopened': 'required' },
    },
  ])
  expect(preview.skipped).toEqual(new Map([[rule, 2n]]))
  expect(preview.added).toBe(1)
  expect(preview.removed).toBe(1)
})

it.each<Fill>(['required', 'off', 'undecided'])(
  'fills only newly added rows and columns with %s',
  (fill) => {
    const draft = { ...shape, columns: [...shape.columns, 'action:edit'] }
    const preview = generateVariants(draft, catalog, saved, null, fill)
    expect(preview.variants).toHaveLength(8)
    expect(preview.added).toBe(6)
    expect(preview.variants[0].cells['action:save']).toBe('not_applicable')
    expect(preview.variants[0].cells['behavior:reopened']).toBeUndefined()
    expect(preview.variants[0].cells['action:edit']).toBe(fill === 'undecided' ? undefined : fill)
    expect(preview.variants[1].cells['action:save']).toBe(fill === 'undecided' ? undefined : fill)
    expect(preview.variants[2].cells['behavior:reopened']).toBe('off')
    const next = generateVariants(
      draft,
      catalog,
      { ...draft, variants: preview.variants },
      null,
      fill,
    )
    expect(next).toMatchObject({ variants: preview.variants, added: 0, removed: 0 })
  },
)

it('retains decisions through a split and flags conflicting cells on merge without choosing a winner', () => {
  const rows = saved.variants.map(({ config }) => config)
  const split = generateVariants(
    { ...shape, dimensions: [...shape.dimensions, 'format'] },
    catalog,
    saved,
    rows,
    'required',
  )
  expect(split.variants).toHaveLength(6)
  expect(split.variants.slice(0, 3).every((v) => v.cells['behavior:reopened'] === 'off')).toBe(true)
  const merged = generateVariants(
    { ...shape, dimensions: ['os', 'state'] },
    catalog,
    saved,
    rows,
    'required',
  )
  expect(merged.variants).toEqual([{ config: { os: 'Linux', state: 'Active' }, cells: {} }])
  expect(merged.conflicts).toBe(2)
  const dropped = generateVariants({ ...shape, columns: [] }, catalog, saved, rows, 'off')
  expect(dropped.removedDecisions).toBe(3)
  expect(dropped.variants.map((v) => v.cells)).toEqual([{}, {}])
})

it('keeps dimension names that are also object properties and compares values literally', () => {
  const dimensions = [{ key: 'constructor', name: 'Builder', values: ['x=y', 'x|y', ' x '] }]
  const draft = { ...shape, dimensions: ['constructor'] }
  const preview = generateVariants(draft, { ...catalog, dimensions }, undefined, null, 'undecided')
  expect(preview.variants.map((row) => row.config)).toEqual([
    { constructor: 'x=y' },
    { constructor: 'x|y' },
    { constructor: ' x ' },
  ])
})

it('skips invalid subtrees and never saves a truncated generation when there are too many variants', () => {
  const dimensions = Array.from({ length: 10 }, (_, index) => ({
    key: 'axis' + index,
    name: 'Axis ' + index,
    values: Array.from({ length: 100 }, (_, i) => String(i)),
  }))
  const draft = { ...shape, dimensions: dimensions.map((d) => d.key) }
  const rule = { key: 'invalid', when: {}, reason: 'Invalid combination', invalid: true }
  const result = generateVariants(draft, { dimensions, exclusions: [rule] }, undefined, null, 'off')
  expect(result.skipped.get(rule)).toBe(100n ** 10n)
  expect(result.variants).toEqual([])
  expect(() => generateVariants(draft, { ...catalog, dimensions }, undefined, null, 'off')).toThrow(
    /16,384 variants/,
  )
})
