// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import type { SpecMatrix } from '../../generated'
import { ChatDockContext, useDockState } from '../../shell/chatDock'
import { preparedRun } from './__tests__/run'
import { SpecGrid } from './SpecGrid'
import { attachResults } from './projection'

afterEach(cleanup)
const run = preparedRun()
const definition = run.plan.definition
const source = { target_id: run.target_id, revision: 10, dirty: false }
const frozen = { ...source, run_id: run.id }
function props(matrix: SpecMatrix) {
  return {
    source,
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

function WithChat(props: ComponentProps<typeof SpecGrid>) {
  const dock = useDockState(props.source.target_id, 'matrix')
  return (
    <ChatDockContext.Provider value={dock}>
      <SpecGrid {...props} />
      {dock.open && <output aria-label="Chat selection">{JSON.stringify(dock.selected)}</output>}
    </ChatDockContext.Provider>
  )
}

const selection = () => JSON.parse(screen.getByLabelText('Chat selection').textContent!)

it('picks one exact cell or row through filters without ticking, inspecting or launching', async () => {
  const user = userEvent.setup()
  const view = props({
    ...matrix,
    dimensions: ['host', 'mode'],
    variants: Array.from({ length: 40 }, (_, i) => ({
      config: { host: 'runner', mode: 'variant-' + i },
      cells: { 'behavior:denied': 'required' },
    })),
  })
  const launchRow = vi.fn()
  render(<WithChat {...view} launchRow={launchRow} />)
  const start = () => user.click(screen.getByRole('button', { name: 'Select for chat' }))
  await user.type(screen.getByRole('searchbox'), 'variant-39')
  await start()
  const column = screen.getByRole('checkbox', { name: /Denies access for all/ })
  expect(column.hasAttribute('disabled')).toBe(true)
  await user.click(column)
  expect(screen.queryByRole('button', { name: /Run variant/ })).toBeNull()
  const cell = screen.getByRole('button', { name: /Select cell for chat · Denies access/ })
  const reveal = vi.fn()
  cell.closest('td')!.scrollIntoView = reveal
  await user.click(cell)
  expect(reveal).toHaveBeenCalledWith({ block: 'nearest', inline: 'nearest' })
  const row = {
    ...source,
    page: 'matrix',
    key: 'reader',
    kind: 'row',
    config: { host: 'runner', mode: 'variant-39' },
    column: '',
  }
  expect(selection()).toEqual({ ...row, kind: 'cell', column: 'behavior:denied', from: 'required' })
  expect(
    screen.getByRole('checkbox', { name: /Selected for chat/ }).getAttribute('aria-checked'),
  ).toBe('true')
  await start()
  await user.click(screen.getByRole('button', { name: /Select row for chat · host=runner/ }))
  expect(selection()).toEqual(row)
  expect(reveal).toHaveBeenCalledOnce()
  expect(screen.getByRole('rowheader').closest('tr')?.hasAttribute('data-chat-selected')).toBe(true)
  expect(view.change).not.toHaveBeenCalled()
  expect(view.inspect).not.toHaveBeenCalled()
  expect(launchRow).not.toHaveBeenCalled()
})

it('ignores the rest of a double-click if opening chat puts a column tick under the pointer', async () => {
  const user = userEvent.setup()
  const view = props(matrix)
  render(<WithChat {...view} />)
  await user.click(screen.getByRole('button', { name: 'Select for chat' }))
  await user.click(screen.getByRole('button', { name: /Select cell for chat .*mode=safe/ }))
  const column = screen.getByRole('checkbox', { name: /Denies access for all/ })
  fireEvent.click(column, { detail: 2 })
  expect(view.change).not.toHaveBeenCalled()
  expect(selection()).toMatchObject({ kind: 'cell', config: { mode: 'safe' } })
  await user.click(column)
  expect(view.change).toHaveBeenCalledOnce()
})

it('uses the saved cell for Alt shortcuts and keeps ordinary edits separate', async () => {
  const user = userEvent.setup()
  const view = props(matrix)
  const saved = { ...matrix, variants: matrix.variants.map((v) => ({ ...v, cells: {} })) }
  render(<WithChat {...view} base={saved} source={{ ...source, dirty: true }} />)
  const checkbox = screen.getByRole('checkbox', { name: /Denies access · mode=safe/ })
  fireEvent.click(checkbox, { altKey: true })
  expect(selection()).toEqual({
    ...source,
    page: 'matrix',
    kind: 'cell',
    key: 'reader',
    column: 'behavior:denied',
    config: { mode: 'safe' },
    dirty: true,
  })
  fireEvent.click(screen.getByText('free'), { altKey: true })
  expect(selection()).toMatchObject({ kind: 'row', config: { mode: 'free' } })
  checkbox.focus()
  await user.keyboard('{ArrowDown}{Alt>}{Enter}{/Alt}')
  expect(selection()).toMatchObject({ kind: 'cell', config: { mode: 'free' } })
  expect(view.change).not.toHaveBeenCalled()
  expect(view.inspect).not.toHaveBeenCalled()
  await user.click(checkbox)
  expect(view.change).toHaveBeenCalledOnce()
})

it('reserves chat shortcuts on bulk controls without ticking a column or all rows', async () => {
  const user = userEvent.setup()
  const view = props(matrix)
  render(<WithChat {...view} />)
  const column = screen.getByRole('checkbox', { name: /Denies access for all/ })
  fireEvent.click(column, { altKey: true })
  const all = screen.getByRole('checkbox', { name: 'All matching variants' })
  all.focus()
  await user.keyboard('{Alt>}{Enter}{/Alt}')
  expect(screen.queryByLabelText('Chat selection')?.textContent).toBeFalsy()
  screen.getByRole('checkbox', { name: /All columns for mode=safe/ }).focus()
  await user.keyboard('{Alt>}{Enter}{/Alt}')
  expect(selection()).toMatchObject({ kind: 'row', config: { mode: 'safe' } })
  expect(view.change).not.toHaveBeenCalled()
  await user.click(column)
  expect(view.change).toHaveBeenCalledOnce()
})

it('selects inapplicable and frozen cells for reference and cancels without changing the pin', async () => {
  const user = userEvent.setup()
  const view = props({
    ...matrix,
    variants: [{ config: { mode: 'safe' }, cells: { 'behavior:denied': 'not_applicable' } }],
  })
  const ui = render(<WithChat {...view} disabled />)
  const start = () => user.click(screen.getByRole('button', { name: 'Select for chat' }))
  await start()
  await user.click(screen.getByRole('button', { name: /Select cell for chat .*Not applicable/ }))
  expect(selection()).toMatchObject({ kind: 'cell', from: 'not_applicable' })
  ui.rerender(<WithChat {...view} source={frozen} />)
  expect(screen.queryByRole('button', { name: /Selected for chat/ })).toBeNull()
  await start()
  const cell = screen.getByRole('button', { name: /Select cell for chat/ })
  cell.focus()
  await user.keyboard('{Enter}')
  expect(selection()).toMatchObject({ kind: 'cell', run_id: run.id })
  await start()
  await user.keyboard('{Escape}')
  await start()
  await user.click(screen.getByRole('button', { name: 'Cancel selection' }))
  expect(selection()).toMatchObject({ kind: 'cell', run_id: run.id })
  expect(view.change).not.toHaveBeenCalled()
  expect(view.inspect).not.toHaveBeenCalled()
})

it('shows the five execution lights and opens only the selected row regardless of other cell intent', async () => {
  const user = userEvent.setup(),
    view = props(matrix)
  render(<SpecGrid {...view} source={frozen} />)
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
  render(<SpecGrid {...view} />)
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
  render(<SpecGrid {...view} source={frozen} />)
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
  render(<SpecGrid {...view} disabled />)
  expect(screen.getByText('Base')).toBeTruthy()
  expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
  await userEvent.click(screen.getByRole('button', { name: /Denies access · Default · Undecided/ }))
  expect(view.inspect).toHaveBeenCalledWith({
    matrix: 'reader',
    behavior: 'denied',
    configuration: {},
  })
})
