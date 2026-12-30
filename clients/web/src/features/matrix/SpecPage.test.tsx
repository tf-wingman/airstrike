// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { ApiError } from '../../connection'
import { MatrixPage } from './MatrixPage'
import { MatrixDrafts } from './drafts'

const run = preparedRun()
const matrix: SpecMatrix = {
  name: 'Read access',
  key: 'reader',
  description: 'Check access for a role.',
  dimensions: ['mode'],
  values: {},
  columns: ['behavior:denied'],
  variants: [{ config: { mode: 'safe' }, cells: { 'behavior:denied': 'required' } }],
}
const second: SpecMatrix = {
  ...matrix,
  key: 'outside',
  name: 'Other',
  variants: [{ config: { mode: 'safe' }, cells: { 'behavior:denied': 'off' } }],
}
const definition = { ...run.plan.definition, matrices: [second, matrix] }
run.plan.definition = definition
const key = JSON.stringify({ matrix: 'reader' })
const workspace = {
  target: { id: run.target_id },
  snapshot: { definition },
  route: {} as { id?: string; sub?: string },
  revision: 1,
  openRuns: [],
  runs: [run],
  latestRun: run,
  canWrite: true,
  stale: false,
  api: {
    productCases: vi.fn(),
    preview: vi.fn(),
    run: vi.fn(),
    matrixPage: vi.fn(),
    previewProduct: vi.fn(),
    saveMatrixCells: vi.fn(),
  },
  refresh: vi.fn(),
  notice: vi.fn(),
  navigate: vi.fn(),
  launch: vi.fn(),
  saveDefinition: vi.fn(),
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
beforeEach(() => {
  workspace.route = {}
  workspace.revision = 1
  workspace.canWrite = true
  workspace.api.productCases.mockImplementation(async ({ revision, offset }) => ({
    revision,
    offset,
    links: [],
  }))
  workspace.api.preview.mockImplementation(async (scope) => ({ ...run.plan, scope }))
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  workspace.target.id = run.target_id
  workspace.snapshot.definition = definition
})

it('converts picked rows only after reviewing the selected default at the same revision', async () => {
  const user = userEvent.setup()
  workspace.route = { sub: key }
  const converted = { ...matrix, product: { default: 'required' as const }, variants: [] }
  workspace.api.previewProduct.mockImplementation(async (query) => ({
    revision: 1,
    matrix:
      query.default === 'required'
        ? converted
        : {
            ...converted,
            product: {
              default: query.default,
              overrides: [
                { config: { mode: 'safe' }, cells: { 'behavior:denied': { intent: 'required' } } },
              ],
            },
          },
    added: 1,
    totals: { rows: 2, required: query.default === 'required' ? 2 : 1 },
  }))
  render(<MatrixPage />)
  await user.click(await screen.findByRole('button', { name: 'Use all combinations' }))
  await screen.findByText(/1 picked row kept/)
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await user.selectOptions(screen.getByLabelText('Default coverage'), 'required')
  await screen.findByText('Every new combination will be ticked.')
  expect(workspace.api.previewProduct.mock.lastCall![0]).toEqual({
    revision: 1,
    matrix: 'reader',
    default: 'required',
  })
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  expect(workspace.saveDefinition).toHaveBeenCalledExactlyOnceWith(
    { ...definition, matrices: [second, converted] },
    expect.any(String),
    1,
  )
})

it('uses the whole matrix count when exceptions untick every required default', async () => {
  const config = { mode: 'safe' }
  const exception = { 'behavior:denied': { intent: 'off' as const } }
  const product: SpecMatrix = {
    ...matrix,
    variants: [],
    product: { default: 'required', overrides: [{ config, cells: exception }] },
  }
  workspace.snapshot.definition = { ...definition, matrices: [product] }
  workspace.route = { sub: key }
  workspace.api.matrixPage.mockResolvedValue({
    matrix: product.key,
    revision: 1,
    total: 1,
    matrix_totals: { rows: 1, required: 0, off: 1, undecided: 0, not_applicable: 0 },
    offset: 0,
    columns: product.columns,
    rows: [{ config, cells: exception }],
  })
  render(<MatrixPage />)
  await screen.findByRole('checkbox', { name: /Denies access · mode=safe/ })
  expect((screen.getByRole('button', { name: 'Run matrix' }) as HTMLButtonElement).disabled).toBe(
    true,
  )
})

it('can leave a stale product cell link and return to the first page', async () => {
  const user = userEvent.setup()
  const product = { ...matrix, variants: [], product: { default: 'off' as const } }
  workspace.snapshot.definition = { ...definition, matrices: [product] }
  workspace.route = {
    sub: JSON.stringify({
      matrix: matrix.key,
      configuration: { mode: 'removed' },
      behavior: 'denied',
    }),
  }
  workspace.api.matrixPage.mockImplementation(async ({ focus }) => {
    if (focus) throw new Error('Outside this matrix view')
    return {
      revision: 1,
      matrix: matrix.key,
      columns: matrix.columns,
      total: 1,
      offset: 0,
      rows: [{ config: { mode: 'safe' }, cells: { 'behavior:denied': { intent: 'off' } } }],
    }
  })
  const view = render(<MatrixPage />)
  await user.click(await screen.findByRole('button', { name: 'Reset view' }))
  expect(workspace.navigate).toHaveBeenCalledWith('matrix', undefined, key)
  workspace.route = { sub: key }
  view.rerender(<MatrixPage />)
  await screen.findByRole('checkbox', { name: /Denies access · mode=safe/ })
  expect(workspace.api.matrixPage.mock.lastCall![0].focus).toBeUndefined()
})

it('pages a product and saves only the edited coordinate at the reviewed revision', async () => {
  const user = userEvent.setup()
  const product: SpecMatrix = { ...matrix, variants: [], product: { default: 'required' } }
  workspace.snapshot.definition = { ...definition, matrices: [product] }
  workspace.route = { sub: key }
  workspace.api.matrixPage.mockImplementation(async ({ revision, offset, columns }) => ({
    matrix: matrix.key,
    revision,
    total: 1_000_000,
    matrix_totals: { rows: 1_000_000, required: 999_999, off: 1, undecided: 0, not_applicable: 0 },
    offset,
    columns,
    rows: [
      {
        config: { mode: offset ? 'last' : 'safe' },
        cells: { 'behavior:denied': { intent: 'required' } },
      },
    ],
  }))
  render(<MatrixPage />)
  await screen.findByRole('checkbox', { name: /Denies access · mode=safe/ })
  expect(screen.getByText('999,999 required in matrix')).toBeTruthy()
  expect(screen.getByText(/1–32 of 1,000,000 configurations/)).toBeTruthy()
  const page = screen.getByRole('spinbutton', { name: 'Configuration page' })
  await user.clear(page)
  await user.type(page, '31250')
  await user.click(screen.getByRole('button', { name: 'Go' }))
  await user.click(await screen.findByRole('checkbox', { name: /Denies access · mode=last/ }))
  expect(workspace.api.matrixPage.mock.lastCall![0]).toMatchObject({
    revision: 1,
    offset: 999968,
    limit: 32,
  })
  expect(
    (screen.getByRole('button', { name: 'Previous configurations' }) as HTMLButtonElement).disabled,
  ).toBe(true)
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  await waitFor(() => expect(workspace.refresh).toHaveBeenCalledOnce())
  expect(workspace.api.saveMatrixCells).toHaveBeenCalledExactlyOnceWith({
    revision: 1,
    reason: expect.any(String),
    edits: [
      {
        matrix: matrix.key,
        config: { mode: 'last' },
        column: 'behavior:denied',
        from: 'required',
        intent: 'off',
        reset_expected: false,
      },
    ],
  })
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  expect(product.variants).toEqual([])
})

it('restores unsaved ticks after navigation, isolated by Target and cleared on sign-out', async () => {
  const user = userEvent.setup()
  workspace.route = { sub: key }
  const page = () => (
    <MatrixDrafts>
      <MatrixPage />
    </MatrixDrafts>
  )
  const view = render(page())
  await user.click(await screen.findByRole('checkbox', { name: /Denies access · mode=safe/ }))
  view.rerender(<MatrixDrafts>Test cases</MatrixDrafts>)
  workspace.route = {}
  workspace.target.id = 'other'
  view.rerender(page())
  expect(screen.getByRole('table', { name: 'Read access execution' })).toBeTruthy()
  workspace.target.id = run.target_id
  view.rerender(page())
  expect(
    screen.getByRole('checkbox', { name: /Denies access · mode=safe · Unticked/ }),
  ).toBeTruthy()
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  view.rerender(<div>Signed out</div>)
  view.rerender(page())
  expect(screen.getByRole('table', { name: 'Read access execution' })).toBeTruthy()
})

it('opens the selected matrix at the latest matching run and drills down to its exact frozen cell', async () => {
  const user = userEvent.setup()
  render(<MatrixPage />)
  expect(screen.getByRole('table', { name: 'Read access execution' })).toBeTruthy()
  expect(workspace.api.preview).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: /Denies access · mode=safe · Pass/ }))
  const [, id, value] = workspace.navigate.mock.calls.at(-1)!
  expect(id).toBe(run.id)
  expect(JSON.parse(value)).toEqual({
    matrix: 'reader',
    configuration: { mode: 'safe' },
    behavior: 'denied',
  })
  await user.click(screen.getByRole('button', { name: 'Specification' }))
  expect(workspace.navigate).toHaveBeenLastCalledWith('matrix', undefined, key)
})

it('explains an unselected sheet and keeps the working link at the same matrix', async () => {
  const user = userEvent.setup()
  const sub = JSON.stringify({ matrix: 'outside' })
  workspace.route = { id: run.id, sub }
  render(<MatrixPage />)
  expect(screen.getByText(/no requirements from this matrix/)).toBeTruthy()
  expect(screen.getByText('2 matrices')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'View specification' }))
  expect(workspace.navigate).toHaveBeenCalledWith('matrix', undefined, sub)
})

it('plans only the open specification and rejects facts from a broader preview', async () => {
  workspace.route = { sub: key }
  workspace.api.preview.mockResolvedValueOnce(run.plan)
  const view = render(<MatrixPage />)
  expect(await screen.findByText(/preview did not match this matrix/i)).toBeTruthy()
  expect(workspace.api.preview).toHaveBeenCalledWith(
    expect.objectContaining({ matrix: 'reader', policy: 'exhaustive' }),
    expect.any(AbortSignal),
  )
  workspace.route = { sub: JSON.stringify({ matrix: 'outside' }) }
  view.rerender(<MatrixPage />)
  expect(workspace.api.preview).toHaveBeenLastCalledWith(
    expect.objectContaining({ matrix: 'outside' }),
    expect.any(AbortSignal),
  )
  expect(screen.queryByText(/preview did not match this matrix/i)).toBeNull()
})

it('opens a preview for this matrix or one exact saved row and never runs an unsaved tick', async () => {
  const user = userEvent.setup()
  workspace.route = { sub: key }
  render(<MatrixPage />)
  const button = await screen.findByRole('button', { name: 'Run matrix' })
  await user.click(button)
  expect(workspace.launch).toHaveBeenCalledWith({ matrix_id: 'reader' })
  await user.click(screen.getByRole('button', { name: /Run configuration · mode=safe/ }))
  expect(workspace.launch).toHaveBeenLastCalledWith({
    matrix_id: 'reader',
    variant: { mode: 'safe' },
  })
  await user.click(screen.getByRole('checkbox', { name: /Denies access · mode=safe/ }))
  expect(screen.queryByRole('button', { name: /Run configuration/ })).toBeNull()
  expect(button.hasAttribute('disabled')).toBe(true)
  await user.click(button)
  expect(workspace.launch).toHaveBeenCalledTimes(2)
})

it('opens the saved matrix selected for launch when a run contains shared checks', () => {
  const previous = workspace.latestRun
  workspace.latestRun = {
    ...run,
    plan: { ...run.plan, scope: { ...run.plan.scope, matrix: 'outside' } },
  }
  try {
    render(<MatrixPage />)
    expect(screen.getByRole('heading', { name: 'Other' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Run matrix' })).toBeNull()
  } finally {
    workspace.latestRun = previous
  }
})

it('opens a row run on its selected checks even when that row is on a later page', async () => {
  const user = userEvent.setup()
  const previous = workspace.latestRun
  const others = Array.from({ length: 40 }, (_, i) => ({
    config: { mode: 'other-' + i },
    cells: { 'behavior:denied': 'required' as const },
  }))
  workspace.latestRun = {
    ...run,
    plan: {
      ...run.plan,
      scope: { ...run.plan.scope, matrix: 'reader', when: { mode: ['safe'] } },
      definition: {
        ...definition,
        matrices: [{ ...matrix, variants: [...others, ...matrix.variants] }],
      },
    },
  }
  try {
    render(<MatrixPage />)
    expect(screen.getByText(/1 of 41 configurations/)).toBeTruthy()
    expect(screen.getByRole('button', { name: /Denies access · mode=safe · Pass/ })).toBeTruthy()
    expect(screen.queryByText('other-0')).toBeNull()
    const toggle = screen.getByRole('button', { name: 'This run only', pressed: true })
    await user.click(toggle)
    expect(screen.getByText('other-0')).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'Next configurations' }))
    await user.click(toggle)
    expect(screen.getByText(/1 of 41 configurations/)).toBeTruthy()
    expect(workspace.api.preview).not.toHaveBeenCalled()
  } finally {
    workspace.latestRun = previous
  }
})

it('saves only the edited matrix at the reviewed revision and preserves its shared test case', async () => {
  const user = userEvent.setup()
  workspace.route = { sub: key }
  render(<MatrixPage />)
  await user.click(await screen.findByRole('checkbox', { name: /Denies access · mode=safe/ }))
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  expect(screen.getByText(/1 change · 0 ticked · 1 unticked/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  const [next, reason, rev] = workspace.saveDefinition.mock.calls[0]
  expect(next).toEqual({
    ...definition,
    matrices: [second, { ...matrix, origin: 'manual', variants: second.variants }],
  })
  expect(reason).toContain('reader')
  expect(rev).toBe(1)
  expect(matrix.variants[0].cells['behavior:denied']).toBe('required')
})

it('keeps a stale draft visible and never applies its decisions to a new revision', async () => {
  const user = userEvent.setup()
  workspace.route = { sub: key }
  const view = render(<MatrixPage />)
  await user.click(await screen.findByRole('checkbox', { name: /All matching rows/ }))
  workspace.revision++
  view.rerender(<MatrixPage />)
  expect(screen.getByText(/draft is still visible/i)).toBeTruthy()
  const save = screen.getByRole('button', { name: 'Save changes' }) as HTMLButtonElement
  expect(save.disabled).toBe(true)
  await user.click(save)
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  expect(screen.getByRole('button', { name: /Denies access · mode=safe · Unticked/ })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Discard' }))
  expect(
    screen.getByRole('checkbox', { name: /Denies access · mode=safe · Required/ }),
  ).toBeTruthy()
})

it('lets an operator correct an individual intent in the inspector without adding any test cases', async () => {
  const user = userEvent.setup()
  workspace.route = {
    sub: JSON.stringify({ matrix: 'reader', configuration: { mode: 'safe' }, behavior: 'denied' }),
  }
  render(<MatrixPage />)
  await user.selectOptions(await screen.findByLabelText('Coverage'), 'not_applicable')
  expect(screen.getByText(/Unsaved matrix edits/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Edit expected behavior' })).toBeNull()
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
})

it.each([
  { text: 'Deny', behaviors: ['denied'] },
  { text: 'Refuse', behaviors: [] },
])(
  'can replace or extend the inherited "$text" expectation and tick without stale assertions',
  async (expected) => {
    const user = userEvent.setup()
    const config = { mode: 'safe' }
    const column = 'behavior:denied'
    const product: SpecMatrix = {
      ...matrix,
      variants: [],
      product: {
        default: 'required',
        columns: { [column]: { expected } },
      },
    }
    workspace.snapshot.definition = { ...definition, matrices: [product] }
    workspace.route = {
      sub: JSON.stringify({ matrix: matrix.key, configuration: config, behavior: 'denied' }),
    }
    workspace.api.matrixPage.mockResolvedValue({
      matrix: matrix.key,
      revision: 1,
      total: 1,
      offset: 0,
      columns: [column],
      rows: [{ config, cells: { [column]: { intent: 'required', expected } } }],
    })
    const view = render(<MatrixPage />)
    const input = await screen.findByLabelText('Expected behavior for this cell')
    expect(workspace.api.matrixPage.mock.calls[0][0].focus).toEqual(config)
    await user.type(input, 'Refuse overwrite')
    expect((input as HTMLTextAreaElement).value).toBe('Refuse overwrite')
    expect(screen.getByText(/needs an assertion/)).toBeTruthy()
    await user.selectOptions(screen.getByLabelText('Coverage'), 'off')
    expect(workspace.api.saveMatrixCells).not.toHaveBeenCalled()
    workspace.route = { sub: key }
    view.rerender(<MatrixPage />)
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    expect(workspace.api.saveMatrixCells).toHaveBeenCalledExactlyOnceWith({
      revision: 1,
      reason: expect.any(String),
      edits: [
        {
          matrix: matrix.key,
          config,
          column,
          from: 'required',
          intent: 'off',
          expected: { text: 'Refuse overwrite', behaviors: [] },
          reset_expected: false,
        },
      ],
    })
    expect(product.product?.columns?.[column].expected).toEqual(expected)
  },
)

it('does not display a different named matrix for a missing link or old revision', async () => {
  workspace.route = { sub: JSON.stringify({ matrix: 'removed' }) }
  const view = render(<MatrixPage />)
  expect(screen.getByText('Matrix not found')).toBeTruthy()
  workspace.route = {}
  workspace.revision = 2
  workspace.api.preview.mockImplementationOnce(async (scope) => ({
    ...run.plan,
    scope,
    revision: 2,
  }))
  view.rerender(<MatrixPage />)
  expect(screen.getByRole('table', { name: 'Other specification' })).toBeTruthy()
})

it('edits saved cells without a plan and refreshes a rejected revision without losing the draft', async () => {
  const user = userEvent.setup()
  const config = { mode: 'safe' }
  const column = 'behavior:denied'
  workspace.snapshot.definition = {
    ...definition,
    matrices: [{ ...matrix, variants: [], product: { default: 'off' } }],
  }
  workspace.route = {
    sub: JSON.stringify({ matrix: matrix.key, configuration: config, behavior: 'denied' }),
  }
  workspace.api.preview.mockRejectedValueOnce(new Error('Narrow this plan'))
  workspace.api.matrixPage.mockResolvedValue({
    matrix: matrix.key,
    revision: 1,
    total: 1,
    offset: 0,
    columns: [column],
    rows: [{ config, cells: { [column]: { intent: 'off' } } }],
  })
  workspace.api.saveMatrixCells.mockRejectedValueOnce(
    new ApiError('Revision changed', 'conflict', 409),
  )
  const view = render(<MatrixPage />)
  const input = await screen.findByLabelText('Expected behavior for this cell')
  await user.type(input, 'Viewer cannot edit')
  workspace.route = { sub: key }
  view.rerender(<MatrixPage />)
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  await screen.findByText('Revision changed')
  expect(workspace.refresh).toHaveBeenCalledOnce()
  workspace.revision = 2
  view.rerender(<MatrixPage />)
  expect(screen.getByText(/draft is still visible/i)).toBeTruthy()
  expect(workspace.api.saveMatrixCells).toHaveBeenCalledTimes(1)
})
