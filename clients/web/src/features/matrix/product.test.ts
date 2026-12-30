import { expect, it } from 'vitest'
import type { MatrixPage, SpecMatrix } from '../../generated'
import { expectedAt, matrixEdits, pageView, productLookup } from './product'
import { preparedRun } from './__tests__/run'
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
  const lookup = productLookup(
    {
      ...preparedRun().plan.definition,
      dimensions: [
        { key: 'os', name: 'OS', values: ['mac'] },
        { key: 'role', name: 'Role', values: ['reader', 'editor'] },
      ],
    },
    matrix,
  )!
  const reader = lookup.row({ os: 'mac', role: 'reader' })!
  expect(reader.intent(column)).toBeUndefined()
  expect(reader.required()).toBe(false)
  expect(reader.expected(column)).toEqual(expected)
  expect(lookup.row({ ...config, role: 'editor' })!.intent(column)).toBe('required')
  expect(lookup.row({ ...config, role: 'unknown' })).toBeUndefined()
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
