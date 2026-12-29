import { expect, it } from 'vitest'
import type { Definition } from '../../generated'
import { changesBetween, needsOwner, parseDefinition } from './definition'

const original: Definition = {
  hosts: [],
  resources: [],
  dimensions: [
    { key: 'os', name: 'Platform', values: ['BSD', 'Linux'] },
    { key: 'arch', name: 'Architecture', values: ['arm64'] },
  ],
  exclusions: [],
  actions: [],
  behaviors: [],
  cases: [],
  campaigns: [],
  agents: [],
  programs: [],
}

it('preserves omitted collections and explicitly reviews removals in supplied arrays', () => {
  const updated = parseDefinition('{"dimensions":[]}', original)
  expect(updated.agents).toBe(original.agents)
  expect(original.dimensions).toHaveLength(2)
  expect(changesBetween(original, updated)).toMatchObject([
    { section: 'dimensions', kind: 'Removed', key: 'os' },
    { section: 'dimensions', kind: 'Removed', key: 'arch' },
  ])
})

it('reviews named matrix imports against revisions that predate matrices', () => {
  const matrix = {
    key: 'editing',
    name: 'Editing',
    description: '',
    dimensions: ['os'],
    values: {},
    columns: ['action:save'],
    variants: [{ config: { os: 'Linux' }, cells: { 'action:save': 'required' } }],
  }
  const updated = parseDefinition(JSON.stringify({ matrices: [matrix] }), original)
  expect(changesBetween(original, updated)).toEqual([
    { section: 'matrices', kind: 'Added', key: 'editing', after: matrix },
  ])
  expect(parseDefinition('{"cases":[]}', updated).matrices).toBe(updated.matrices)
  expect(changesBetween(updated, parseDefinition('{"matrices":[]}', updated))).toEqual([
    { section: 'matrices', kind: 'Removed', key: 'editing', before: matrix },
  ])
  expect(changesBetween(original, { ...original, matrices: [] })).toEqual([])
})

it('identifies changed values and record order separately from object field order', () => {
  const updated = parseDefinition(
    JSON.stringify({
      dimensions: [
        { values: ['arm64'], name: 'Architecture', key: 'arch' },
        { ...original.dimensions[0], values: ['Linux', 'BSD'] },
        { key: 'variant', name: 'Variant', values: ['a', 'b'] },
      ],
    }),
    original,
  )
  const changes = changesBetween(original, updated)
  expect(changes.map(({ kind, key }) => [kind, key])).toEqual([
    ['Changed', 'os'],
    ['Added', 'variant'],
    ['Reordered', 'Record order'],
  ])
  expect(needsOwner(changes)).toBe(false)
})

it('flags inventory edits even for imported raw definitions', () => {
  for (const collection of ['hosts', 'resources']) {
    const updated = parseDefinition(JSON.stringify({ [collection]: [{ key: 'entry' }] }), original)
    expect(needsOwner(changesBetween(original, updated))).toBe(true)
  }
})

it.each([
  'null',
  '[]',
  '{}',
  '{"__proto__":[]}',
  '{"actions":{}}',
  '{"agents":[null]}',
  '{"cases":[{"key":"../a"}]}',
  '{"hosts":[{"key":"a"},{"key":"a"}]}',
])('rejects a malformed definition %s', (text) => {
  expect(() => parseDefinition(text, original)).toThrow()
})
