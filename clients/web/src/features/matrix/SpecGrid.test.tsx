// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { SpecGrid } from './SpecGrid'
import { attachResults } from './projection'

afterEach(cleanup)
const run = preparedRun()
const definition = run.plan.definition
function props(matrix: SpecMatrix) {
  return {
    definition,
    matrix,
    base: matrix,
    facts: attachResults(run.plan.obligations, run.assessment.cells),
    disabled: false,
    change: vi.fn(),
    inspect: vi.fn(),
  }
}

const matrix: SpecMatrix = {
  key: 'reader',
  name: 'Reader',
  description: '',
  dimensions: ['mode'],
  columns: ['behavior:denied'],
  values: {},
  variants: [
    { config: { mode: 'safe' }, cells: { 'behavior:denied': 'required' } },
    { config: { mode: 'free' }, cells: { 'behavior:denied': 'off' } },
  ],
}

it('shows the five execution lights and opens only the selected row regardless of other cell intent', async () => {
  const user = userEvent.setup(),
    view = props(matrix)
  render(<SpecGrid {...view} frozen />)
  const table = screen.getByRole('table', { name: 'Reader execution' })
  expect(within(table).queryByRole('checkbox')).toBeNull()
  expect(within(table).getAllByRole('row')).toHaveLength(3)
  const legend = within(screen.getByRole('group', { name: 'Execution lights' }))
  expect(legend.getAllByRole('button')).toHaveLength(5)
  await user.click(legend.getByRole('button', { name: 'Pass 1' }))
  expect(within(table).queryByText('free')).toBeNull()
  await user.click(within(table).getByRole('button', { name: /Denies access · mode=safe · Pass/ }))
  expect(view.inspect).toHaveBeenCalledWith({
    matrix: 'reader',
    behavior: 'denied',
    configuration: { mode: 'safe' },
  })
  expect(view.change).not.toHaveBeenCalled()
})

it('pins distinct dimensions before the tick columns and targets a page or every matching variant', async () => {
  const user = userEvent.setup(),
    view = props({
      ...matrix,
      dimensions: ['zone', 'mode'],
      variants: Array.from({ length: 70 }, (_, i) => ({
        config: { zone: 'rack-' + i, mode: i % 2 ? 'off' : 'safe' },
        cells: { 'behavior:denied': 'off' },
      })),
    })
  render(<SpecGrid {...view} frozen={false} />)
  const table = screen.getByRole('table', { name: 'Reader specification' })
  const headers = within(table).getAllByRole('columnheader')
  expect(headers).toHaveLength(3)
  expect(headers[0].textContent).toMatch(/^zone/)
  expect(within(headers[0]).getByText('This page')).toBeTruthy()
  expect(headers.slice(1).map((h) => h.textContent)).toEqual(['Mode', 'Denies access'])
  await user.click(screen.getByRole('button', { name: 'Filters' }))
  await user.selectOptions(screen.getByLabelText('Mode'), 'safe')
  await user.click(screen.getByRole('button', { name: 'Next variants' }))
  await user.click(screen.getByRole('checkbox', { name: 'This page only' }))
  expect(view.change).toHaveBeenLastCalledWith(
    { rows: [64, 66, 68], columns: matrix.columns },
    'required',
  )
  await user.click(screen.getByRole('checkbox', { name: 'All matching variants across pages' }))
  expect(view.change).toHaveBeenLastCalledWith(
    { rows: Array.from({ length: 35 }, (_, i) => i * 2), columns: matrix.columns },
    'required',
  )
  await user.type(screen.getByRole('searchbox'), 'rack-68')
  await user.click(
    screen.getByRole('checkbox', { name: 'Denies access for all 1 matching variant' }),
  )
  expect(view.change).toHaveBeenLastCalledWith({ rows: [68], columns: matrix.columns }, 'required')
})

it('keeps repeated row labels distinct in compact mode and lets readers expand every axis', async () => {
  const entries = ['red', 'blue']
  const view = props({
    ...matrix,
    dimensions: ['mode', 'color', 'shape'],
    variants: entries.map((color) => ({
      config: { mode: 'shared', color, shape: 'fixed' },
      cells: {},
    })),
  })
  render(<SpecGrid {...view} frozen />)
  const table = screen.getByRole('table')
  expect(
    within(table)
      .getAllByRole('rowheader')
      .map((h) => h.querySelector('small')?.textContent),
  ).toEqual(entries)
  const button = screen.getByRole('button', { name: '3 dimensions' })
  expect(button.getAttribute('aria-expanded')).toBe('false')
  await userEvent.click(button)
  expect(button.getAttribute('aria-expanded')).toBe('true')
  expect(screen.getByRole('columnheader', { name: 'shape' })).toBeTruthy()
})

it('keeps a dimensionless base variant and viewers can inspect without toggling', async () => {
  const view = props({ ...matrix, dimensions: [], variants: [{ config: {}, cells: {} }] })
  render(<SpecGrid {...view} frozen={false} disabled />)
  expect(screen.getByText('Base')).toBeTruthy()
  expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
  await userEvent.click(screen.getByRole('button', { name: /Denies access · Default · Undecided/ }))
  expect(view.inspect).toHaveBeenCalledWith({
    matrix: 'reader',
    behavior: 'denied',
    configuration: {},
  })
})
