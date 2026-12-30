import { expect, it } from 'vitest'
import type { ProgramRole, Run, SpecMatrix, TargetDetail } from '../../generated'
import type { Page } from '../../routes'
import { preparedRun } from '../matrix/__tests__/run'
import { matrixSelection } from '../matrix/chatSelection'
import { newCampaign, newHost, newResource } from '../resources/records'
import { fixture } from '../settings/fixture'
import { describeView, pageView } from './chatView'

const runId = '0194403d-3000-729d-8bc8-943947110111'
const jobId = '0194403d-3000-729d-8bc8-943947110112'
const otherId = '0194403d-3000-729d-8bc8-943947110113'
const matrix: SpecMatrix = {
  name: 'Read access',
  key: 'reader',
  description: '',
  dimensions: ['mode'],
  values: {},
  columns: ['behavior:denied'],
  variants: [
    { config: { mode: 'safe' }, cells: { 'behavior:denied': 'off' } },
    { config: { mode: 'guest' }, cells: {} },
  ],
}
const cell = { matrix: 'reader', behavior: 'denied', configuration: { mode: 'safe' } }

function example() {
  const run = preparedRun()
  const { target, snapshot } = fixture()
  const { definition } = run.plan
  const targetId = target.id
  run.id = runId
  run.jobs[0].id = jobId
  run.target_id = run.plan.target_id = targetId
  run.plan.revision = target.revision
  run.plan.scope.matrix = matrix.key
  definition.matrices = [{ ...matrix, key: 'other' }, matrix]
  definition.agents = snapshot.definition.agents
  definition.agents[0].instructions = 'sensitive'
  definition.hosts = [{ ...newHost(), key: 'server', name: 'Server', notes: 'sensitive' }]
  definition.resources = [{ ...newResource(), key: 'gpu', disabled: true }]
  definition.campaigns = [{ ...newCampaign(), key: 'quick', retired: true }]
  definition.programs = [
    {
      key: 'paper',
      parent: 'report_renderer',
      kind: 'renderer',
      name: 'Paper',
      active: true,
      content: 'sensitive',
    },
  ]
  const detail: TargetDetail = { target, definition: structuredClone(definition) }
  function view(page: Page, id?: string, sub?: string, latest?: Run) {
    return pageView({ page, targetId, id, sub }, detail, latest)
  }
  return { view, run, detail, targetId }
}

it('pins the inherited or overridden saved intent for a product coordinate', () => {
  const { detail, view } = example()
  const product: SpecMatrix = { ...matrix, variants: [], product: { default: 'required' } }
  detail.definition.matrices = [product]
  const inspect = () => view('matrix', undefined, JSON.stringify(cell))
  expect(inspect()).toMatchObject({
    kind: 'cell',
    key: 'reader',
    column: 'behavior:denied',
    config: cell.configuration,
    from: 'required',
  })
  product.product!.overrides = [
    { config: cell.configuration, cells: { 'behavior:denied': { intent: 'off' } } },
  ]
  expect(inspect().from).toBe('off')
  product.values = { mode: ['unavailable'] }
  expect(inspect().kind).toBe('matrix')
})

it('resolves a saved matrix cell with exact values and prior intent, including undecided', () => {
  const { view, detail, targetId } = example()
  const selected = view('matrix', undefined, JSON.stringify({ ...cell, token: 'sensitive' }))
  expect(selected).toEqual({
    target_id: targetId,
    revision: detail.target.revision,
    page: 'matrix',
    kind: 'cell',
    key: matrix.key,
    config: cell.configuration,
    column: 'behavior:denied',
    from: 'off',
    dirty: false,
  })
  expect(describeView(selected, detail.definition)).toEqual({
    title: 'Read access · Denies access',
    detail: 'Mode=safe',
  })
  const guest = view(
    'matrix',
    undefined,
    JSON.stringify({ ...cell, configuration: { mode: 'guest' } }),
  )
  expect(guest.kind).toBe('cell')
  expect(guest.from).toBeUndefined()
})

it('labels a picked row by its full configuration without inventing a column', () => {
  const { view, detail } = example()
  const row = matrixSelection(view('matrix'), matrix, 1)
  expect(describeView(row, detail.definition)).toEqual({
    title: 'Read access · Row',
    detail: 'Mode=guest',
  })
  expect(row.column).toBe('')
})

it('never guesses a checkbox for filtered, grouped, invalid or incomplete matrix links', () => {
  const { view } = example()
  for (const sub of [
    '@rules',
    '{',
    JSON.stringify({ matrix: 'reader' }),
    JSON.stringify({ ...cell, configuration: {} }),
    JSON.stringify({ ...cell, configuration: { mode: 'unknown' } }),
    JSON.stringify({ ...cell, behavior: 'invalid' }),
    JSON.stringify({ ...cell, matrix: 'missing' }),
  ]) {
    const selected = view('matrix', undefined, sub)
    expect(['matrix', '']).toContain(selected.kind)
    expect(selected.column).toBe('')
  }
})

it('follows the active frozen sheet on the landing page and distinguishes a working link', () => {
  const { view, run, detail } = example()
  expect(view('matrix', undefined, undefined, run)).toMatchObject({ key: 'reader', run_id: runId })
  expect(view('matrix', undefined, JSON.stringify(cell), run)).not.toHaveProperty('run_id')
  detail.target.revision++
  detail.definition.matrices = []
  expect(view('matrix', undefined, undefined, run)).not.toHaveProperty('run_id')
  expect(view('matrix', runId, JSON.stringify(cell), run)).toMatchObject({
    kind: 'cell',
    key: 'reader',
    run_id: runId,
    revision: detail.target.revision,
  })
  expect(view('matrix', otherId, JSON.stringify(cell), run)).toMatchObject({
    kind: 'run',
    run_id: otherId,
  })
  expect(view('matrix', 'invalid', JSON.stringify(cell), run).kind).toBe('')
})

it('forwards only saved identities and switch states across Target sections', () => {
  const { view } = example()
  const selections: [Page, string, string | undefined, string, string, boolean][] = [
    ['hosts', 'server', undefined, 'host', 'server', true],
    ['hosts', '~resource', 'gpu', 'resource', 'gpu', false],
    ['agents', 'lead', undefined, 'agent', 'lead', true],
    ['campaigns', 'quick', undefined, 'campaign', 'quick', false],
    ['cases', 'private', undefined, 'case', 'private', true],
    ['programs', 'report_renderer', 'paper', 'program', 'paper', true],
  ]
  for (const [page, id, sub, kind, key, enabled] of selections) {
    const context = view(page, id, sub)
    expect(context).toMatchObject({ kind, key, enabled })
    expect(JSON.stringify(context)).not.toContain('sensitive')
  }
})

it('ignores references to inactive drawers, mismatched roles, draft forms and other Targets', () => {
  const { view, run, detail } = example()
  const inactive = [
    view('hosts', 'server', '~add'),
    view('hosts', '~resource', '~new'),
    view('campaigns', 'quick', '~copy'),
    view('agents', '~archive', 'lead'),
    view('cases', 'private', '{'),
    view('cases', '~new'),
    view('programs', 'result_parser', 'paper'),
    view('overview', 'arbitrary'),
    view('results', undefined, undefined, { ...run, target_id: otherId }),
    pageView({ targetId: otherId, page: 'hosts', id: 'server' }, detail),
  ]
  for (const item of inactive) {
    expect(item).toMatchObject({ kind: '', key: '', config: {} })
    expect(item).not.toHaveProperty('enabled')
  }
})

it('preserves run and job identities without treating a comparison or assignment as a job', () => {
  const { view, run } = example()
  expect(view('runs', runId, jobId, run)).toMatchObject({
    kind: 'job',
    job_id: jobId,
    run_id: runId,
  })
  expect(view('runs', runId, otherId, run)).not.toHaveProperty('job_id')
  expect(view('results', runId, otherId, run)).not.toHaveProperty('job_id')
  expect(view('results', undefined, undefined, run)).toMatchObject({ kind: 'run', key: runId })
  const frozen = view(
    'cases',
    'private',
    JSON.stringify({ run: runId, assignment: 'assignment' }),
    run,
  )
  expect(frozen).toMatchObject({ kind: 'case', key: 'private', job_id: jobId, run_id: runId })
  expect(frozen).not.toHaveProperty('enabled')
  expect(view('cases', 'private', otherId, run)).toMatchObject({ kind: 'run', run_id: otherId })
  expect(view('incidents', otherId)).toMatchObject({ kind: 'incident', key: otherId })
})

it('describes only known settings, revisions and catalog roles', () => {
  const { view, detail, targetId } = example()
  expect(view('settings', 'access')).toMatchObject({ kind: 'settings', key: 'access' })
  expect(view('settings', 'invalid')).toMatchObject({ kind: 'settings', key: 'general' })
  expect(view('settings', 'revisions', '2')).toMatchObject({ kind: 'revision', key: '2' })
  expect(view('settings', 'revisions', '300')).toMatchObject({ kind: 'settings', key: 'revisions' })
  const role: ProgramRole = {
    key: 'test_executor',
    name: 'Executor',
    kind: 'core',
    ownership: 'core',
    description: '',
    caller: '',
    content: 'sensitive',
    digest: '',
  }
  const builtIn = pageView({ targetId, page: 'programs', id: role.key }, detail, null, {
    roles: [role],
  })
  expect(builtIn).toMatchObject({ kind: 'program_role', key: 'test_executor' })
  expect(builtIn).not.toHaveProperty('enabled')
  expect(describeView(builtIn, detail.definition).detail).toBe('Built-in Program')
})
