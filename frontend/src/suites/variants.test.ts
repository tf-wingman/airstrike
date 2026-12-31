import { describe, expect, it } from 'vitest'
import { parseJson } from '../json'
import type { Variant } from './records'
import { dimensions, filterVariants, literal, matrix } from './variants'

const variants: Variant[] = [
  { id: 'a', inputs: { user: 'editor', limit: 1 }, expected: { reply: 200, saved: 1 } },
  { id: 'b', inputs: { user: 'editor', limit: 1, field: null }, expected: { reply: 200, saved: null } },
  { id: 'c', inputs: { user: 'viewer', limit: 2, field: 'null' }, expected: { reply: 403, saved: 2 } }
]

describe('case family views', () => {
  it('distinguishes adjacent 64-bit integers from each other and from text', () => {
    const variants = parseJson('[{"id":"a","inputs":{"n":9007199254740992}},' +
      '{"id":"b","inputs":{"n":9007199254740993}},{"id":"c","inputs":{"n":"9007199254740993"}}]', 'response') as Variant[]
    expect(dimensions(variants, 'inputs')[0].values).toEqual(['9007199254740992', '9007199254740993', '"9007199254740993"'])
    expect(filterVariants(variants, { n: '9007199254740993' })).toEqual([variants[1]])
  })

  it('preserves outcomes and variant IDs when two dimensions group different outcomes', () => {
    const grid = matrix(variants, 'limit', 'user')
    const grouped = grid.cells.get('1')?.get('"editor"')
    expect(grouped?.map(v => [v.id, v.expected?.saved])).toEqual([['a', 1], ['b', null]])
    expect(grid.cells.get('1')?.get('"viewer"')).toBeUndefined()
    expect(grid.rows).toEqual(['1', '2'])
    expect(grid.columns).toEqual(['"editor"', '"viewer"'])
  })

  it('filters on precise typed values including missing, null and quoted strings', () => {
    const field = dimensions(variants, 'inputs').find(d => d.name === 'field')
    expect(field?.values).toEqual(['Missing', 'null', '"null"'])
    expect(filterVariants(variants, { field: 'null', user: '"editor"' })).toEqual([variants[1]])
    expect(filterVariants(variants, { field: 'Missing' })).toEqual([variants[0]])
    expect(filterVariants(variants, {})).toHaveLength(3)
    expect(dimensions(variants.slice(0, 2), 'expected').map(d => d.values.length)).toEqual([1, 2])
  })

  it('preserves object inputs regardless of key order and treats inherited keys as missing', () => {
    expect(literal({ b: [1, 2], a: true })).toBe(literal({ a: true, b: [1, 2] }))
    expect(filterVariants(variants, { constructor: 'Missing' })).toHaveLength(3)
    expect(literal([])).not.toEqual(literal({}))
    expect(matrix([], 'a', 'b').rows).toEqual([])
  })
})
