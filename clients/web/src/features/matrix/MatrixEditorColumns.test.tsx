// @vitest-environment jsdom
import { useState } from 'react'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it } from 'vitest'
import { preparedRun } from './__tests__/run'
import {
  MatrixEditorColumns,
  selectedCatalog,
  type ColumnKind,
  type Draft,
} from './MatrixEditorColumns'

afterEach(cleanup)

function open() {
  const catalog = preparedRun().plan.definition
  let result: Draft
  function Builder() {
    const [adding, setAdding] = useState<ColumnKind>()
    const [draft, setDraft] = useState<Draft>({
      catalog,
      matrix: {
        key: 'draft',
        name: 'Draft',
        description: '',
        dimensions: [],
        columns: [],
        values: {},
        variants: [],
      },
    })
    result = draft
    return (
      <MatrixEditorColumns
        draft={draft}
        onChange={setDraft}
        adding={adding}
        setAdding={setAdding}
      />
    )
  }
  render(<Builder />)
  const user = userEvent.setup()
  const click = (name: string) => user.click(screen.getByRole('button', { name }))
  const choose = (name: string, value: string) =>
    user.selectOptions(screen.getByLabelText(name), value)
  const type = (name: string, value: string) => user.type(screen.getByLabelText(name), value)
  return {
    click,
    choose,
    type,
    user,
    current: () => result.matrix,
    selected: () => selectedCatalog(catalog, result),
  }
}

it('orders reusable and inline parameters and limits their values locally', async () => {
  const { click, choose, type, user, current, selected } = open()
  await click('Add parameter')
  await choose('Choose parameter', 'mode')
  await click('Add to matrix')
  await click('Add parameter')
  await type('Parameter name', 'OS')
  await type('Values', 'Linux, BSD, Linux')
  await click('Add to matrix')
  expect(screen.getByRole('alert').textContent).toContain('distinct values')
  await user.clear(screen.getByLabelText('Values'))
  await type('Values', 'Linux, BSD{Enter}macOS')
  await click('Add to matrix')
  await click('Move OS up')
  expect(current().dimensions).toEqual(['os', 'mode'])
  await user.click(screen.getByText('OS'))
  await user.click(screen.getByLabelText('BSD'))
  expect(current().values).toEqual({ os: ['Linux', 'macOS'] })
  expect(selected().dimensions[1].values).toEqual(['Linux', 'BSD', 'macOS'])
  await click('Remove OS')
  expect(current().values).toEqual({})
  expect(selected().dimensions).toEqual(preparedRun().plan.definition.dimensions)
})

it('lets the author correct oversized and invalid parameter values before adding the column', async () => {
  const { click, choose, type, user, current } = open()
  await click('Add parameter')
  await choose('Choose parameter', '+')
  await type('Parameter name', 'Location')
  const input = screen.getByLabelText('Values')
  for (const [text, message] of [
    [Array.from({ length: 1025 }, (_, i) => String(i)).join(','), '1,024 values'],
    ['North\tWest', 'control characters'],
    ['é'.repeat(513), '1,024 UTF-8 bytes'],
  ]) {
    await user.clear(input)
    await user.paste(text)
    await click('Add to matrix')
    expect(screen.getByRole('alert').textContent).toContain(message)
    expect(current().dimensions).toEqual([])
  }
  await user.clear(input)
  await user.paste('é'.repeat(512))
  await click('Add to matrix')
  expect(current().dimensions).toEqual(['location'])
})

it('limits a large parameter to all matching values across pages without editing the shared list', async () => {
  const { click, choose, type, current, selected, user } = open()
  await click('Add parameter')
  await choose('Choose parameter', '+')
  await type('Parameter name', 'Location')
  const east = Array.from({ length: 49 }, (_, i) => 'East ' + i)
  const all = ['West', ...east]
  await user.click(screen.getByLabelText('Values'))
  await user.paste(all.join(','))
  await click('Add to matrix')
  await user.click(screen.getByText('Location'))
  await type('Filter Location values', 'east')
  expect(current().values).toEqual({})
  await click('Keep only 49 matches')
  expect(current().values).toEqual({ location: east })
  expect(selected().dimensions[1].values).toEqual(all)
  await type('Filter Location values', 'missing')
  expect(screen.getByText('No matching values')).toBeTruthy()
  expect(screen.queryByText(/Keep only/)).toBeNull()
  await click('Use all values')
  expect(current().values).toEqual({})
  expect(screen.getByLabelText('West')).toBeTruthy()
})

it('keeps grouped operations separate from individual expected behaviors and only saves referenced additions', async () => {
  const { click, choose, type, current, selected } = open()
  await click('Add operation')
  await choose('Choose operation', 'read')
  await click('Add to matrix')
  await click('Add expected behavior')
  expect(screen.getByText(/All operations are grouped/)).toBeTruthy()
  await click('Cancel expected behavior')
  await click('Remove Read')
  await click('Add expected behavior')
  await choose('Choose expected behavior', 'denied')
  await click('Add to matrix')
  await click('Add operation')
  expect(screen.queryByLabelText('Choose operation')).toBeNull()
  await type('Operation name', 'Print')
  await click('Add to matrix')
  await click('Move Print up')
  expect(current().columns).toEqual(['action:print', 'behavior:denied'])
  await click('Remove Print')
  expect(selected().actions).toHaveLength(1)
  await click('Add expected behavior')
  await type('Expected behavior name', 'Private output')
  await choose('Parent operation', 'print')
  await click('Add to matrix')
  expect(current().columns).toEqual(['behavior:denied', 'behavior:private-output'])
  expect(selected().actions[1].key).toBe('print')
  expect(selected().behaviors[1]).toMatchObject({ action: 'print', expectation: 'unspecified' })
})
