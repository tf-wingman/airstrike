// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { Definition, SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { MatrixEditor } from './MatrixEditor'

const matrix: SpecMatrix = {
  key: 'reads',
  name: 'File reads',
  description: 'Permissions',
  origin: 'inferred',
  dimensions: ['os', 'role'],
  values: {},
  columns: ['action:read'],
  variants: [
    { config: { os: 'A', role: 'Editor' }, cells: { 'action:read': 'required' } },
    { config: { os: 'A', role: 'Viewer' }, cells: { 'action:read': 'off' } },
  ],
}
function definition(): Definition {
  return {
    ...preparedRun().plan.definition,
    matrices: [matrix],
    dimensions: [
      { key: 'os', name: 'OS', values: ['A', 'B', 'C', 'D'] },
      { key: 'role', name: 'Role', values: ['Editor', 'Viewer'] },
    ],
    exclusions: [
      {
        key: 'old',
        when: { os: ['D'], role: ['Viewer'] },
        invalid: true,
        reason: 'Unsupported viewer',
      },
    ],
  }
}
const workspace = {
  revision: 5,
  canWrite: true,
  stale: false,
  snapshot: { definition: definition() },
  saveDefinition: vi.fn(),
  api: { previewMatrix: vi.fn() },
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
beforeEach(() => {
  workspace.revision = 5
  workspace.stale = false
  workspace.canWrite = true
  workspace.snapshot.definition = definition()
  workspace.saveDefinition.mockReset()
  workspace.api.previewMatrix.mockReset()
})
afterEach(cleanup)
const button = (name: string) => screen.getByRole('button', { name }) as HTMLButtonElement
const preview = () => within(screen.getByRole('table', { name: 'Configuration preview' }))
const saved = () => workspace.saveDefinition.mock.calls[0][0] as Definition
function editor(create = false, current = matrix) {
  const onSaved = vi.fn()
  const onClose = vi.fn()
  const panel = (
    <MatrixEditor matrix={create ? undefined : current} onClose={onClose} onSaved={onSaved} />
  )
  const view = render(panel)
  const user = userEvent.setup()
  const click = (label: string) => user.click(button(label))
  const choose = (label: string, option: string) =>
    user.selectOptions(screen.getByLabelText(label), option)
  return { user, view, click, choose, onSaved, onClose }
}

it('immediately regenerates supported combinations when the operator selects all values', async () => {
  const current: SpecMatrix = {
    ...matrix,
    values: { os: ['A'] },
    profiles: [
      { name: 'Editing', when: { os: ['A', 'B'], role: ['Editor'] } },
      { name: 'Viewing', when: { os: ['A', 'C', 'D'], role: ['Viewer'] } },
    ],
  }
  workspace.snapshot.definition.matrices = [current]
  const { user, click } = editor(false, current)
  expect(screen.getByText('2 rows')).toBeTruthy()
  const axis = screen.getByText('OS', { selector: 'summary' })
  await user.click(axis)
  await user.click(within(axis.closest('details')!).getByRole('button', { name: 'Use all values' }))
  expect(screen.getByText('4 rows')).toBeTruthy()
  expect(screen.getByText('2 added · 0 removed')).toBeTruthy()
  expect(screen.getByText(/3 combinations fall outside/)).toBeTruthy()
  expect(screen.getByText('1 omitted as invalid')).toBeTruthy()
  expect((screen.getByLabelText('New cells') as HTMLSelectElement).value).toBe('off')
  expect(preview().getAllByText('Unticked')).toHaveLength(3)
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await click('Pick rows')
  expect(screen.getByText('4 rows')).toBeTruthy()
  await click('Save changes')
  expect(saved().matrices![0]).toEqual({
    ...current,
    origin: 'manual',
    values: {},
    variants: [
      ...current.variants,
      { config: { os: 'B', role: 'Editor' }, cells: { 'action:read': 'off' } },
      { config: { os: 'C', role: 'Viewer' }, cells: { 'action:read': 'off' } },
    ],
  })
})

it('previews a parameter checkbox change without widening on reopen and protects removals', async () => {
  const { user, click } = editor()
  expect(screen.getByText('2 configurations')).toBeTruthy()
  await user.click(screen.getByText('OS', { selector: 'summary' }))
  await user.click(screen.getByLabelText('A'))
  expect(screen.getByText('5 configurations')).toBeTruthy()
  expect(screen.getByText('5 added · 2 removed')).toBeTruthy()
  expect(button('Save changes').disabled).toBe(true)
  await user.click(screen.getByLabelText('A'))
  expect(screen.getByText('7 configurations')).toBeTruthy()
  await click('Save changes')
  expect(saved().matrices![0].variants.slice(0, 2)).toEqual(matrix.variants)
})

it('rejects an unsupported manual row and explains an empty automatic result', async () => {
  const current = { ...matrix, profiles: [{ name: 'A only', when: { os: ['A'] } }] }
  workspace.snapshot.definition.matrices = [current]
  const { user, click, choose } = editor(false, current)
  await choose('OS', 'B')
  await click('Add configuration')
  expect(screen.getByRole('alert').textContent).toContain('No supported combination')
  await user.click(screen.getByText('OS', { selector: 'summary' }))
  await user.click(screen.getByLabelText('A'))
  expect(screen.getByText(/No supported combinations match/)).toBeTruthy()
  expect(button('Save changes').disabled).toBe(true)
})

it('defines a compatibility profile independently of the selected local values', async () => {
  const current = { ...matrix, values: { os: ['A'] } }
  workspace.snapshot.definition.matrices = [current]
  const { user, click } = editor(false, current)
  const summary = screen.getByText('Supported combinations', { selector: 'summary' })
  const profiles = within(summary.closest('details')!)
  await user.click(summary)
  await click('Add profile')
  expect(button('Save changes').disabled).toBe(true)
  await user.type(profiles.getByLabelText('Profile name'), 'Supported OS')
  await user.click(profiles.getByLabelText('A'))
  await user.click(profiles.getByLabelText('B'))
  await click('Done')
  expect(button('Remove OS').disabled).toBe(true)
  expect(screen.getByText('2 rows')).toBeTruthy()
  const axis = screen.getByText('OS', { selector: 'summary' })
  await user.click(axis)
  await user.click(within(axis.closest('details')!).getByRole('button', { name: 'Use all values' }))
  expect(screen.getByText('4 rows')).toBeTruthy()
  await click('Edit profile Supported OS')
  await user.click(profiles.getByLabelText('C'))
  await click('Done')
  expect(screen.getByText('6 rows')).toBeTruthy()
  await click('Save changes')
  expect(saved().matrices![0].profiles).toEqual([
    { name: 'Supported OS', when: { os: ['A', 'B', 'C'] } },
  ])
  expect(saved().matrices![0].variants.slice(0, 2)).toEqual(current.variants)
  expect(
    saved()
      .matrices![0].variants.slice(2)
      .every((v) => v.cells['action:read'] === 'off'),
  ).toBe(true)
})

it('creates visible configurations, shared declarations and the matrix in one revision', async () => {
  delete workspace.snapshot.definition.matrices
  workspace.api.previewMatrix.mockImplementation(async ({ definition, query }) => ({
    ...query,
    total: 2,
    rows: ['Text', 'Image'].map((format) => ({
      config: { format },
      cells: { 'action:read': { intent: definition.matrices[0].product.default } },
    })),
  }))
  const { user, click, choose, onSaved } = editor(true)
  expect(screen.getByText(/first matrix is saved/)).toBeTruthy()
  await user.type(screen.getByLabelText('Matrix name'), 'Opening files')
  await click('Add parameter')
  await choose('Choose parameter', '+')
  await user.type(screen.getByLabelText('Parameter name'), 'Format')
  await user.type(screen.getByLabelText('Values'), 'Text, Image')
  expect(button('Create matrix').disabled).toBe(true)
  await click('Add to matrix')
  await click('Add operation')
  await choose('Choose operation', 'read')
  await click('Add to matrix')
  await screen.findByRole('table', { name: 'Configuration preview' })
  expect(preview().getAllByText('Undecided')).toHaveLength(2)
  await choose('Default coverage', 'required')
  await screen.findByRole('table', { name: 'Configuration preview' })
  expect(preview().getAllByText('Ticked')).toHaveLength(2)
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await click('Create matrix')
  expect(workspace.saveDefinition).toHaveBeenCalledExactlyOnceWith(
    {
      ...workspace.snapshot.definition,
      dimensions: [
        ...workspace.snapshot.definition.dimensions,
        { name: 'Format', key: 'format', values: ['Text', 'Image'] },
      ],
      matrices: [
        {
          name: 'Opening files',
          key: 'opening-files',
          origin: 'manual',
          description: '',
          columns: ['action:read'],
          dimensions: ['format'],
          values: {},
          product: { default: 'required' },
          variants: [],
        },
      ],
    },
    'Create matrix opening-files',
    5,
  )
  expect(onSaved).toHaveBeenCalledWith('opening-files')
})

it('uses the exact reviewed product, never its sample rows, when widening a parameter', async () => {
  const current: SpecMatrix = {
    ...matrix,
    values: { os: ['A'] },
    variants: [],
    product: {
      default: 'required',
      overrides: [
        {
          config: { os: 'A', role: 'Viewer' },
          cells: { 'action:read': { intent: 'off', expected: { text: 'Refuse' } } },
        },
      ],
    },
  }
  workspace.snapshot.definition.matrices = [current]
  workspace.api.previewMatrix.mockImplementation(async ({ definition, query }) => ({
    ...query,
    total: definition.matrices[0].values.os ? 2 : 1_000_000,
    rows: [
      { config: { os: 'A', role: 'Editor' }, cells: { 'action:read': { intent: 'required' } } },
    ],
  }))
  const { user, click } = editor(false, current)
  await screen.findByText('2 rows')
  const axis = screen.getByText('OS', { selector: 'summary' })
  await user.click(axis)
  await user.click(within(axis.closest('details')!).getByRole('button', { name: 'Use all values' }))
  expect(button('Save changes').disabled).toBe(true)
  await screen.findByText(/1,000,000 rows/)
  await click('Save changes')
  expect(saved().matrices![0]).toMatchObject({ values: {}, variants: [], product: current.product })
  expect(workspace.api.previewMatrix.mock.lastCall![0].definition).toEqual(saved())
})

it('retains the exact sparse selection when editing metadata and adding manual rows', async () => {
  const { user, click, choose, onSaved } = editor()
  expect(screen.getByText(/Inferred matrix/)).toBeTruthy()
  expect(screen.getByText('2 configurations')).toBeTruthy()
  await click('Add configuration')
  expect(screen.getByRole('alert').textContent).toContain('already in the table')
  await choose('OS', 'D')
  await choose('Role', 'Viewer')
  await click('Add configuration')
  expect(screen.getByRole('alert').textContent).toContain('Unsupported viewer')
  await choose('Role', 'Editor')
  await click('Add configuration')
  await user.type(screen.getByLabelText('Matrix name'), ' policy')
  await click('Save changes')
  expect(saved().matrices).toEqual([
    {
      ...matrix,
      name: 'File reads policy',
      origin: 'manual',
      variants: [...matrix.variants, { config: { os: 'D', role: 'Editor' }, cells: {} }],
    },
  ])
  expect(onSaved).toHaveBeenCalledWith('reads')
})

it('previews constraints and additions and persists the reviewed page-independent selection', async () => {
  const { click, choose } = editor()
  expect(screen.queryByText(/Review compatibility/)).toBeNull()
  await click('Generate configurations')
  expect(screen.getByText('7 configurations')).toBeTruthy()
  expect(screen.getByText(/Review compatibility for 5 new configurations/)).toBeTruthy()
  expect(screen.getByText('1 omitted as invalid')).toBeTruthy()
  expect(preview().getAllByRole('row')).toHaveLength(6)
  await choose('New cells', 'required')
  expect(preview().getAllByText('Ticked')).toHaveLength(4)
  expect(preview().getByText('Unticked')).toBeTruthy()
  await click('Next configurations')
  await click('Remove configuration 7')
  expect(screen.getByText('6 configurations')).toBeTruthy()
  await click('Save changes')
  const variants = saved().matrices![0].variants
  expect(variants).toHaveLength(6)
  expect(variants.slice(0, 2)).toEqual(matrix.variants)
  expect(variants.some((v) => v.config.os === 'D')).toBe(false)
})

it('previews expected behavior columns and carries decisions only to matching columns', async () => {
  const [denied] = workspace.snapshot.definition.behaviors
  workspace.snapshot.definition.behaviors = [
    {
      ...denied,
      key: 'allowed',
      name: 'Allows access',
      when: { role: ['Editor'] },
      expectation: 'allow',
    },
    { ...denied, when: { role: ['Viewer'] } },
  ]
  const { click } = editor()
  await click('Expand Read into expected behaviors')
  expect(screen.getByText(/Expected behaviors added later/)).toBeTruthy()
  expect(preview().getByText('Allows access')).toBeTruthy()
  expect(preview().getByText('Denies access')).toBeTruthy()
  expect(preview().getAllByText('Inapplicable')).toHaveLength(2)
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await click('Keep Read grouped')
  expect(preview().getByText('Read')).toBeTruthy()
  await click('Expand Read into expected behaviors')
  await click('Save changes')
  expect(saved().matrices![0]).toMatchObject({
    columns: ['behavior:allowed', 'behavior:denied'],
    variants: [
      { cells: { 'behavior:allowed': 'required', 'behavior:denied': 'not_applicable' } },
      { cells: { 'behavior:allowed': 'not_applicable', 'behavior:denied': 'off' } },
    ],
  })
})

it('blocks expansion that would hide a required group with no matching expected behavior', async () => {
  workspace.snapshot.definition.behaviors[0].when = { role: ['Viewer'] }
  const { click } = editor()
  await click('Expand Read into expected behaviors')
  expect(screen.getByRole('alert').textContent).toContain(
    'Keep Read grouped. No expected behavior matches 1 row',
  )
  expect(button('Save changes').disabled).toBe(true)
  await click('Review issue')
  expect(document.activeElement).toBe(screen.getByRole('region', { name: 'Configurations' }))
  await click('Keep Read grouped')
  await click('Save changes')
  expect(saved().matrices![0].variants).toEqual(matrix.variants)
})

it('recovers from oversized parameter splits without losing saved decisions', async () => {
  const extra = ['Platform', 'Version']
  for (const name of extra) {
    workspace.snapshot.definition.dimensions.push({
      key: name.toLowerCase(),
      name,
      values: Array.from({ length: 100 }, (_, i) => String(i)),
    })
  }
  const { click, choose, user } = editor()
  for (const name of extra) {
    await click('Add parameter')
    await choose('Choose parameter', name.toLowerCase())
    await click('Add to matrix')
  }
  expect(screen.getByText(/exceeds 16,384/)).toBeTruthy()
  expect(button('Save changes').disabled).toBe(true)
  await click('Pick rows from scratch')
  await click('Add configuration')
  expect(preview().getByText('Ticked')).toBeTruthy()
  expect(button('Save changes').disabled).toBe(true)
  await user.click(screen.getByLabelText(/Apply the changes/))
  await click('Save changes')
  expect(saved().matrices![0].variants).toEqual([
    {
      config: { os: 'A', role: 'Editor', platform: '0', version: '0' },
      cells: { 'action:read': 'required' },
    },
  ])
})

it('shows merge conflicts and requires acknowledgement for the specific change', async () => {
  const { user, click } = editor()
  await click('Remove Role')
  expect(screen.getByText(/Conflicting decisions/)).toBeTruthy()
  expect(preview().getByText('Undecided')).toBeTruthy()
  expect(button('Save changes').disabled).toBe(true)
  await click('Review changes')
  expect(document.activeElement).toBe(screen.getByLabelText(/Apply the changes/))
  await user.click(screen.getByLabelText(/Apply the changes/))
  expect(screen.queryByRole('button', { name: 'Review changes' })).toBeNull()
  expect(button('Save changes').disabled).toBe(false)
  await click('Generate configurations')
  expect(button('Save changes').disabled).toBe(true)
  await user.click(screen.getByLabelText(/Apply the changes/))
  await click('Save changes')
  expect(saved().matrices![0].variants).toHaveLength(4)
})

it('does not re-enable implicit execution on retirement or discard declarations on cancel', async () => {
  const { click, user, onSaved } = editor()
  await click('Retire')
  expect(button('Retire matrix').disabled).toBe(true)
  await user.click(screen.getByLabelText(/Disable 1 enabled case/))
  await click('Back')
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await click('Retire')
  expect(button('Retire matrix').disabled).toBe(true)
  await user.click(screen.getByLabelText(/Disable 1 enabled case/))
  await click('Retire matrix')
  expect(saved().matrices).toEqual([])
  expect(saved().cases[0].disabled).toBe(true)
  expect(onSaved).toHaveBeenCalledWith('')
})

it('keeps unrelated cases and matrices intact when retiring one of several matrices', async () => {
  const other = { ...matrix, key: 'other' }
  workspace.snapshot.definition.matrices!.push(other)
  const { click } = editor()
  await click('Retire')
  expect(screen.queryByLabelText(/Disable 1 enabled case/)).toBeNull()
  await click('Retire matrix')
  expect(saved()).toEqual({ ...workspace.snapshot.definition, matrices: [other] })
})

it('keeps a conflicting draft open and prevents stale writes', async () => {
  const { click, view, onSaved } = editor()
  workspace.saveDefinition.mockRejectedValueOnce(new Error('Conflicting change'))
  await click('Save changes')
  expect(screen.getByRole('alert').textContent).toContain('Conflicting change')
  workspace.revision++
  view.rerender(<MatrixEditor matrix={matrix} onSaved={onSaved} onClose={vi.fn()} />)
  expect(screen.getByText(/This target changed/)).toBeTruthy()
  expect(button('Save changes').disabled).toBe(true)
  expect(button('Retire').disabled).toBe(true)
  expect(onSaved).not.toHaveBeenCalled()
})

it('requires explicit review before a product subset discards overrides and their local expectations', async () => {
  const current: SpecMatrix = {
    ...matrix,
    variants: [],
    product: {
      default: 'off',
      overrides: [
        {
          config: { os: 'A', role: 'Viewer' },
          cells: { 'action:read': { intent: 'required', expected: { text: 'Refuse' } } },
        },
        { config: { os: 'B', role: 'Viewer' }, cells: { 'action:read': { intent: 'required' } } },
      ],
    },
  }
  workspace.snapshot.definition.matrices = [current]
  workspace.api.previewMatrix.mockImplementation(async ({ definition, query }) => ({
    ...query,
    total: definition.matrices[0].values.os ? 5 : 7,
    rows: [
      { config: { os: 'B', role: 'Viewer' }, cells: { 'action:read': { intent: 'required' } } },
    ],
  }))
  const { user, click } = editor(false, current)
  await screen.findByText('7 rows')
  const axis = screen.getByText('OS', { selector: 'summary' })
  await user.click(axis)
  await user.click(within(axis.closest('details')!).getByLabelText('A'))
  await screen.findByText(/layout removes 1 column or cell override/)
  expect(button('Save changes').disabled).toBe(true)
  await user.click(screen.getByLabelText('Apply the changes to existing rows and decisions'))
  await click('Save changes')
  expect(saved().matrices![0].product!.overrides).toEqual(current.product!.overrides!.slice(1))
  expect(current.product!.overrides).toHaveLength(2)
  expect(saved()).toEqual(workspace.api.previewMatrix.mock.lastCall![0].definition)
})
