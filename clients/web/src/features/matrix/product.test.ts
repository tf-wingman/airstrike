import { expect, it } from 'vitest'
import type { MatrixPage, SpecMatrix } from '../../generated'
import { expectedAt, matrixEdits, pageView, selectedIntent } from './product'
import { setIntent } from './sheet'

const config = { role: 'reader', os: 'mac' }
const column = 'action:write'
const expected = { text: 'Refuse changes', behaviors: ['denied'] }
const matrix: SpecMatrix = {
  key: 'edit',
  name: 'Edit',
  description: '',
  dimensions: ['os', 'role'],
  values: {},
  columns: [column],
  product: {
    default: 'required',
    overrides: [{ config, cells: { [column]: { intent: 'undecided', expected } } }],
  },
  variants: [],
}
const page: MatrixPage = {
  revision: 3,
  matrix: 'edit',
  columns: [column],
  offset: 999999,
  total: 1000000,
  totals: { rows: 1000000, required: 999999, off: 0, not_applicable: 0, undecided: 1 },
  rows: [{ config, cells: { [column]: { intent: 'undecided', expected } } }],
}

it('projects a distant page without expanding the saved definition', () => {
  const view = pageView(matrix, page)
  expect(matrix.variants).toEqual([])
  expect(view.variants).toEqual([{ config, cells: {} }])
  expect(selectedIntent(matrix, { os: 'mac', role: 'reader' }, column)).toBeUndefined()
  expect(selectedIntent(matrix, { ...config, role: 'editor' }, column)).toBe('required')
  expect(expectedAt(view, 0, column)).toEqual(expected)
})

it('merges a tick and an expectation edit into one conditional write', () => {
  const view = pageView(matrix, page)
  const area = { rows: [0], columns: [column] }
  const next = setIntent(view, area, 'required')
  const correction = {
    matrix: matrix.key,
    column,
    config,
    from: null,
    expected: { text: 'Ask first' },
    reset_expected: false,
  }
  expect(matrixEdits(view, next, [correction])).toEqual([{ ...correction, intent: 'required' }])
  expect(matrixEdits(view, setIntent(next, area, undefined))).toEqual([])
  expect(() => matrixEdits(view, { ...next, variants: [{ config: {}, cells: {} }] })).toThrow(
    'configuration',
  )
})
