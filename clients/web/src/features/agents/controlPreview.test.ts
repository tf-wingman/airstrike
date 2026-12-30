import { expect, it } from 'vitest'
import type { ChatView, SpecMatrix } from '../../generated'
import { matrixSelection } from '../matrix/chatSelection'
import { newHost } from '../resources/records'
import { fixture } from '../settings/fixture'
import { controlPreview } from './controlPreview'

function example() {
  const { snapshot, target } = fixture()
  const table: SpecMatrix = {
    key: 'save',
    name: 'Save',
    description: '',
    dimensions: ['format'],
    values: {},
    origin: 'inferred',
    columns: ['action:write', 'action:read', 'action:share', 'action:send'],
    variants: [
      {
        config: { format: 'PDF' },
        cells: {
          'action:write': 'off',
          'action:read': 'required',
          'action:share': 'not_applicable',
        },
      },
    ],
  }
  snapshot.definition.matrices = [table]
  const source = { target_id: target.id, revision: target.revision, dirty: false }
  const row = matrixSelection(source, table, 0)
  const cell = matrixSelection(source, table, 0, 'action:write')
  function preview(view?: ChatView, text = 'turn this on', owner = true) {
    return controlPreview(text, view, snapshot, 'coordinator', owner)
  }
  return { snapshot, table, cell, row, preview }
}

it('previews an exact product tick without trusting stale or unsupported controls', () => {
  const { snapshot, table, cell, preview } = example()
  snapshot.definition.dimensions = [{ key: 'format', name: 'Format', values: ['PDF', 'HTML'] }]
  table.variants = []
  table.values = { format: ['PDF'] }
  table.product = {
    default: 'required',
    overrides: [{ config: { format: 'PDF' }, cells: { 'action:write': { intent: 'off' } } }],
  }
  expect(preview(cell)).toMatchObject({ label: 'Tick' })
  expect(preview({ ...cell, config: { format: 'HTML' } })?.problem).toContain('changed')
  expect(preview({ ...cell, from: 'required' })?.problem).toContain('changed')
})

it('identifies the exact change, mixed rows, N/A, no-ops and undecided cells', () => {
  const { cell, row, preview } = example()
  expect(preview(cell, 'Turn on this button in this matrix')).toMatchObject({
    action: 'enable',
    label: 'Tick',
    effect: 'Tick 1 cell. No run starts. Marks the matrix manual.',
  })
  expect(preview(cell, 'why is this off?')).toBeUndefined()
  expect(preview(cell, 'turn it off')?.problem).toBe('Already unticked.')
  expect(preview(row, 'toggle this row')).toMatchObject({
    action: 'toggle',
    label: 'Tick',
    effect: 'Tick 2 cells, skip 1 N/A. No run starts. Marks the matrix manual.',
  })
  expect(preview({ ...cell, column: 'action:share', from: 'not_applicable' })?.problem).toContain(
    'applicable',
  )
  expect(
    preview({ ...cell, column: 'action:send', from: undefined }, 'untick this cell')?.label,
  ).toBe('Untick')
})

it('requires a matching saved selection, access and an unchanged revision', () => {
  const { cell, table, preview, snapshot } = example()
  expect(preview(undefined, '/edit turn it on')?.problem).toContain('Select')
  expect(preview(cell, 'enable this host')?.problem).toContain('Select')
  expect(controlPreview('tick this', cell, snapshot, 'analyst', true)?.problem).toContain(
    'Coordinator',
  )
  for (const view of [
    { dirty: true },
    { run_id: 'run' },
    { revision: 2 },
    { config: {} },
    { target_id: 'different' },
    { from: 'required' as const },
  ])
    expect(preview({ ...cell, ...view })?.problem).toBeTruthy()
  expect(preview(cell, 'turn it on', false)?.problem).toContain('owners')
  table.origin = 'approved'
  expect(preview(cell)?.problem).toContain('approved')
})

it('uses the meaning of each switch and protects Coordinators and default Programs', () => {
  const { snapshot, preview, row } = example()
  snapshot.definition.hosts = [{ ...newHost(), key: 'win', disabled: true }]
  const host = { ...row, page: 'hosts', kind: 'host', key: 'win', config: {}, enabled: false }
  expect(preview(host)?.label).toBe('Enable')
  expect(preview({ ...host, enabled: true })?.problem).toContain('changed')
  expect(
    preview(
      { ...host, page: 'agents', kind: 'agent', key: 'lead', enabled: true },
      'disable this Agent',
      false,
    )?.problem,
  ).toContain('Coordinators')
  snapshot.definition.programs = [
    { key: 'default', parent: '', active: false, name: 'Report', kind: 'renderer', content: '' },
  ]
  const program = { ...host, page: 'programs', kind: 'program', key: 'default' }
  expect(preview(program)?.problem).toContain('clone')
  snapshot.definition.programs[0].parent = 'report_renderer'
  expect(preview(program)?.label).toBe('Activate')
})
