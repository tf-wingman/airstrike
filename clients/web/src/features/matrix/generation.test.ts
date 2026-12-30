import { expect, it } from 'vitest'
import type { Exclusion, SpecMatrix } from '../../generated'
import { newBehavior } from './declarations'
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

it('expands actions in place with exactly the applicable checks for each decision', () => {
  const edit = { ...newBehavior('save'), key: 'edit', when: { role: ['Editor'] } }
  const deny = { ...newBehavior('save'), key: 'deny', when: { role: ['Viewer'] } }
  const draft = { ...newBehavior('save'), key: 'draft', expectation: 'unspecified' as const }
  const retired = { ...newBehavior('save'), key: 'retired', expectation: 'not_applicable' as const }
  const expanded = new Map([['action:save', [edit, deny, draft, retired]]])
  const base: SpecMatrix = {
    ...saved,
    variants: [
      ...saved.variants,
      { config: { os: 'macOS', role: 'Viewer', state: 'Active' }, cells: { 'action:save': 'off' } },
      { config: { os: 'macOS', role: 'Viewer', state: 'Archived' }, cells: {} },
    ],
  }
  const selection = base.variants.map((v) => v.config)
  const result = generateVariants(base, catalog, base, selection, 'required', expanded)
  expect(result.columns).toEqual([
    'behavior:edit',
    'behavior:deny',
    'behavior:draft',
    'behavior:retired',
    'behavior:reopened',
  ])
  const na = 'not_applicable'
  expect(result.variants.map((row) => result.columns.map((key) => row.cells[key]))).toEqual([
    ['required', na, 'required', na, 'off'],
    [na, na, na, na, undefined],
    [na, 'off', 'off', na, undefined],
    [undefined, undefined, undefined, undefined, undefined],
  ])
  expect(result.unresolved.size).toBe(0)
  expect(result.removedDecisions).toBe(0)
  expect(base.variants[0].cells['action:save']).toBe('required')
})

it('signals unrepresentable grouped decisions so a missing match stays visible', () => {
  const other = { ...newBehavior('save'), key: 'pdf', when: { format: ['pdf'] } }
  const expanded = new Map([['action:save', [other]]])
  const selection = saved.variants.map((v) => v.config)
  const result = generateVariants(saved, catalog, saved, selection, 'undecided', expanded)
  expect(result.unresolved).toEqual(new Map([['action:save', 1]]))
  const fresh = generateVariants(shape, catalog, undefined, selection, 'off', expanded)
  expect(fresh.unresolved).toEqual(new Map([['action:save', 2]]))
  expect(() =>
    generateVariants(
      shape,
      catalog,
      undefined,
      selection,
      'required',
      new Map([['action:save', []]]),
    ),
  ).toThrow(/at least one expected behavior/)
})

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

it('ignores shared rules outside a matrix value subset before counting preview work', () => {
  const values = Array.from({ length: 64 }, (_, i) => String(i))
  const dimensions = [
    { key: 'a', name: 'Version', values },
    { key: 'b', name: 'Format', values: [...values, ...values.map((v) => 'old' + v)] },
  ]
  const exclusions = Array.from({ length: 700 }, (_, i) => ({
    invalid: true,
    key: 'old' + i,
    reason: 'Legacy format',
    when: { a: [String(i % 64)], b: ['old' + Math.floor(i / 64)] },
  }))
  const draft = { ...shape, dimensions: ['a', 'b'], values: { b: values } }
  const result = generateVariants(draft, { dimensions, exclusions }, undefined, null, 'undecided')
  expect(result.variants).toHaveLength(4096)
  expect(result.skipped.size).toBe(0)
})

const profiled: SpecMatrix = {
  ...saved,
  profiles: [
    { name: 'Linux editing', when: { os: ['Linux'], role: ['Editor'] } },
    {
      name: 'Active editing',
      when: { os: ['Linux', 'macOS'], role: ['Editor'], state: ['Active'] },
    },
    { name: 'Preview', when: { os: ['macOS'], role: ['Viewer'], state: ['Active'] } },
  ],
}

it('generates the union of supported combinations once in dimension order and preserves existing decisions', () => {
  const result = generateVariants(profiled, catalog, saved, null, 'off')
  expect(result).toMatchObject({ unsupported: 4n, added: 3, removed: 1 })
  expect(result.variants[0]).toEqual(saved.variants[0])
  expect(result.variants.slice(1).map((v) => v.config)).toEqual([
    { os: 'Linux', role: 'Editor', state: 'Archived' },
    { os: 'macOS', role: 'Viewer', state: 'Active' },
    { os: 'macOS', role: 'Editor', state: 'Active' },
  ])
  for (const row of result.variants.slice(1))
    expect(row.cells).toEqual({ 'action:save': 'off', 'behavior:reopened': 'off' })
  const full = generateVariants({ ...shape, profiles: [] }, catalog, saved, null, 'off')
  expect(full.unsupported).toBe(0n)
  expect(full.variants).toHaveLength(8)
})

it('intersects profiles with local value subsets and manual picks, including no matches', () => {
  const draft = { ...profiled, values: { state: ['Archived'] } }
  const linux = { os: 'Linux', role: 'Editor', state: 'Archived' }
  const mac = { ...linux, os: 'macOS' }
  const row = { config: linux, cells: {} }
  const preview = generateVariants(draft, catalog, saved, null, 'undecided')
  expect(preview).toMatchObject({ variants: [row], unsupported: 3n })
  const manual = generateVariants(draft, catalog, saved, [mac, mac], 'off')
  expect(manual).toMatchObject({ variants: [], unsupported: 1n })
  const split = generateVariants(draft, catalog, saved, [{ os: 'Linux' }], 'undecided')
  expect(split).toMatchObject({ variants: [row], unsupported: 1n })
  const empty = generateVariants(draft, catalog, saved, [], 'off')
  expect(empty).toMatchObject({ variants: [], unsupported: 0n })
})

it('counts unsupported combinations separately from invalid rows in either axis order', () => {
  const rule = { key: 'legacy', when: { os: ['Linux'] }, invalid: true, reason: 'Legacy' }
  const exclusions = [rule, { ...rule, invalid: false, key: 'skip', when: { os: ['macOS'] } }]
  for (const dimensions of [shape.dimensions, [...shape.dimensions].reverse()]) {
    const result = generateVariants(
      { ...profiled, dimensions },
      { ...catalog, exclusions },
      undefined,
      null,
      'off',
    )
    expect(result.variants).toHaveLength(2)
    expect(result.variants.every((row) => row.config.os === 'macOS')).toBe(true)
    expect(result.skipped).toEqual(new Map([[rule, 2n]]))
    expect(result.unsupported).toBe(4n)
  }
})

it('reports profiles referring to removed parameters or invalid shared values before widening scope', () => {
  const missing = { ...profiled, dimensions: ['os', 'role'] }
  expect(() => generateVariants(missing, catalog, saved, [], 'off')).toThrow(
    /Active editing.*state/,
  )
  const badFilters: SpecMatrix['values'][] = [
    {},
    { role: [] },
    { role: ['Admin'] },
    { role: ['Editor', 'Editor'] },
  ]
  for (const when of badFilters) {
    const invalid = { ...shape, profiles: [{ name: 'Roles', when }] }
    expect(() => generateVariants(invalid, catalog, saved, null, 'off')).toThrow(/Roles/)
  }
})

it('prunes massive products, including profiles ruled out only by the last selected dimension', () => {
  const values = Array.from({ length: 100 }, (_, i) => String(i))
  const dimensions = Array.from({ length: 12 }, (_, i) => ({
    key: 'axis' + i,
    name: 'Axis ' + i,
    values,
  }))
  const keys = dimensions.map((d) => d.key)
  const diagonal = values.map((value) => ({
    name: value,
    when: Object.fromEntries(keys.map((key) => [key, [value]])),
  }))
  const draft: SpecMatrix = {
    ...shape,
    dimensions: keys,
    values: { axis11: values.slice(1) },
    profiles: [...diagonal, { name: 'Other', when: { axis11: ['0'] } }],
  }
  const result = generateVariants(draft, { dimensions, exclusions: [] }, undefined, null, 'off')
  expect(result.variants).toHaveLength(99)
  expect(result.variants.every((row) => new Set(Object.values(row.config)).size === 1)).toBe(true)
  expect(result.unsupported).toBe(100n ** 11n * 99n - 99n)

  const rule = { key: 'all', when: {}, invalid: true, reason: 'Invalid' }
  const sparse = {
    ...draft,
    values: {},
    profiles: [...diagonal, { name: 'One state', when: { axis11: ['0'] } }],
  }
  const invalid = generateVariants(
    sparse,
    { dimensions, exclusions: [rule] },
    undefined,
    null,
    'off',
  )
  const supported = 100n ** 11n + 99n
  expect(invalid.variants).toEqual([])
  expect(invalid.skipped).toEqual(new Map([[rule, supported]]))
  expect(invalid.unsupported).toBe(100n ** 12n - supported)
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
    /16,384 configurations/,
  )
})
