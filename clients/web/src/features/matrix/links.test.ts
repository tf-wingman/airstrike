import { expect, it } from 'vitest'
import type { SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { resolveCell } from './links'
import type { Selection } from './projection'

const { definition } = preparedRun().plan
const matrix: SpecMatrix = {
  name: 'Read access',
  key: 'reader',
  description: '',
  dimensions: ['mode'],
  values: {},
  columns: ['action:read'],
  variants: [{ config: { mode: 'safe' }, cells: {} }],
}
const link = {
  matrix: 'reader',
  action: 'read',
  behavior: 'denied',
  configuration: { mode: 'safe' },
}

it('uses an explicit behavior column or the parent action in a grouped table', () => {
  expect(resolveCell(definition, matrix, link)).toEqual({ index: 0, column: 'action:read' })
  expect(resolveCell(definition, { ...matrix, columns: ['behavior:denied'] }, link)).toEqual({
    index: 0,
    column: 'behavior:denied',
  })
})

it('never binds contradictory or partial deep links to a different checkbox', () => {
  const invalid: Selection[] = [
    { matrix: 'other' },
    { behavior: 'unknown' },
    { action: 'write' },
    { configuration: {} },
    { configuration: { mode: 'safe', other: 'extra' } },
    { configuration: { mode: 'missing' } },
  ]
  for (const override of invalid) {
    expect(resolveCell(definition, matrix, { ...link, ...override })).toBeUndefined()
  }
})
