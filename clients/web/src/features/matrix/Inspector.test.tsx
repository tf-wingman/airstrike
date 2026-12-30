// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { CellIntent, SpecMatrix } from '../../generated'
import { preparedRun } from './__tests__/run'
import { attachResults } from './projection'
import { Inspector } from './Inspector'

const workspace = {
  canWrite: true,
  navigate: vi.fn(),
  ask: vi.fn(),
  revision: 6,
  target: { id: 'target' },
  api: { logs: vi.fn() },
}
vi.mock('../../workspace', () => ({ useWorkspace: () => workspace }))
const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

it('links frozen evidence to its case and job without sending anything to chat', async () => {
  const user = userEvent.setup()
  const run = preparedRun()
  const { plan, assessment } = run
  assessment.checks[0].reason = 'Missing behavior in the plan'
  assessment.checks[0].actual = '\x1b[33m<img src=x>'
  render(
    <Inspector
      run={run}
      plan={plan}
      selection={{ behavior: 'denied' }}
      facts={attachResults(plan.obligations, assessment.cells)}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('Pass · Verified refusal')).toBeTruthy()
  expect(screen.getByText('exit_code equals 1')).toBeTruthy()
  expect(screen.getByText('\\x1b[33m<img src=x>')).toBeTruthy()
  expect(screen.getByText('Missing expected behavior in the plan')).toBeTruthy()
  expect(screen.queryByRole('img')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Edit expected behavior' })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Private resource' }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'private', 'record')
  expect(screen.queryByRole('button', { name: 'Step logs' })).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Open job' }))
  expect(workspace.navigate).toHaveBeenCalledWith('runs', 'record', 'job')
  expect(workspace.ask).not.toHaveBeenCalled()
})

it('loads only the selected attempt on demand and filters the log to this step', async () => {
  const user = userEvent.setup()
  const run = preparedRun()
  const { plan, assessment } = run
  plan.assignments.unshift({
    ...plan.assignments[0],
    key: 'other',
    config: { mode: 'fast' },
    checks: [],
  })
  assessment.checks[0].attempt_id = 'attempt-2'
  const entry = {
    observed_at: run.created_at,
    level: 'info',
    source: 'executor',
    run_id: run.id,
    job_id: 'job',
    attempt_id: 'attempt-2',
  }
  workspace.api.logs.mockResolvedValue({
    entries: [
      { ...entry, sequence: 1, step_key: '_fixture', message: 'Preparation' },
      { ...entry, sequence: 2, step_key: 'step-1', message: 'Access denied' },
    ],
    next: 2,
    more: false,
  })
  render(
    <Inspector
      run={run}
      plan={plan}
      selection={{ behavior: 'denied' }}
      facts={attachResults(plan.obligations, assessment.cells)}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(workspace.api.logs).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Step logs' }))
  expect(await screen.findByText('Access denied')).toBeTruthy()
  expect(screen.queryByText('Preparation')).toBeNull()
  const logs = within(screen.getByRole('region', { name: 'Logs' }))
  const toggle = logs.getByRole('button', { name: 'Filters (1)' })
  expect(toggle.getAttribute('aria-expanded')).toBe('false')
  expect(logs.queryByLabelText('Source')).toBeNull()
  expect(logs.getByText('step-1')).toBeTruthy()
  await user.click(toggle)
  const step = logs.getByRole('combobox', { name: 'Step' }) as HTMLSelectElement
  expect(step.value).toBe('step-1')
  await user.selectOptions(step, '_fixture')
  await user.click(toggle)
  expect(logs.getByText('_fixture')).toBeTruthy()
  expect(logs.getByText('Preparation')).toBeTruthy()
  expect(logs.queryByText('Access denied')).toBeNull()
  await user.click(logs.getByRole('button', { name: 'Clear all' }))
  expect(logs.queryByText('_fixture')).toBeNull()
  expect(logs.getByText('Access denied')).toBeTruthy()
  expect(workspace.api.logs).toHaveBeenCalledOnce()
  expect(workspace.api.logs).toHaveBeenCalledWith(
    'record',
    expect.objectContaining({ job_id: 'job', attempt_id: 'attempt-2' }),
    expect.any(AbortSignal),
  )
  await user.click(screen.getByRole('button', { name: 'Hide step logs' }))
  expect(screen.queryByText('Access denied')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Private resource' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'cases',
    'private',
    JSON.stringify({ run: 'record', assignment: 'assignment' }),
  )
})

it('starts a case for the exact missing obligation without selecting other configurations', async () => {
  const user = userEvent.setup()
  const { plan } = preparedRun()
  plan.obligations[0].disposition = 'missing'
  plan.obligations[0].reason = 'No case maps to this behavior'
  plan.assignments = []
  render(
    <Inspector
      plan={plan}
      selection={{ action: 'read' }}
      facts={plan.obligations}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('No case maps to this behavior')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Add test case' }))
  expect(workspace.navigate).toHaveBeenCalledWith(
    'cases',
    '~new',
    JSON.stringify({ behavior: 'denied', configuration: { mode: 'safe' } }),
  )
})

it('distinguishes an absent field from an observed empty string', () => {
  const run = preparedRun()
  const { plan, assessment } = run
  plan.definition.behaviors[0].check.comparison = 'exists'
  assessment.checks[0].actual = ''
  assessment.checks[0].verdict = 'fail'
  assessment.cells[0].verdict = 'fail'
  render(
    <Inspector
      run={run}
      plan={plan}
      selection={{ behavior: 'denied' }}
      facts={attachResults(plan.obligations, assessment.cells)}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('(absent)')).toBeTruthy()
})

it('links disabled definitions once for the matching variant without implying coverage', async () => {
  const user = userEvent.setup()
  const { plan } = preparedRun()
  const fact = plan.obligations[0]
  fact.disposition = 'missing'
  fact.config.host = 'north'
  fact.reason = 'No enabled case implements this behavior'
  plan.assignments = []
  const test = plan.definition.cases[0]
  test.disabled = true
  test.hosts = ['north']
  test.when = { mode: ['safe'] }
  test.steps.push({ ...test.steps[0], key: 'recheck' })
  plan.definition.cases.push(
    { ...test, key: 'fast', name: 'Fast only', when: { mode: ['fast'] } },
    { ...test, key: 'other', name: 'Other host', hosts: ['south'] },
    { ...test, key: 'absent', name: 'Extra axis', when: { extra: ['x'] } },
    { ...test, key: 'no-steps', name: 'No checks', steps: [] },
  )
  render(
    <Inspector
      plan={plan}
      selection={{ behavior: 'denied', configuration: fact.config }}
      facts={plan.obligations}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('No enabled case implements this expected behavior')).toBeTruthy()
  expect(fact.reason).toBe('No enabled case implements this behavior')
  expect(screen.getByText('Disabled')).toBeTruthy()
  expect(screen.getByText('Case disabled')).toBeTruthy()
  expect(screen.queryByText('Missing case')).toBeNull()
  expect(screen.getByText('Disabled cases supply no assertions to this plan.')).toBeTruthy()
  expect(screen.queryByText(/Fast only|Other host|Extra axis|No checks/)).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Private resource' }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'private', undefined)
  expect(screen.queryByRole('button', { name: 'Open job' })).toBeNull()
})

it('keeps unassigned disabled case links on the frozen revision', async () => {
  const user = userEvent.setup()
  const run = preparedRun()
  const { plan, assessment } = run
  plan.definition.cases.push({
    ...plan.definition.cases[0],
    key: 'suspended',
    disabled: true,
    name: 'Suspended check',
  })
  render(
    <Inspector
      run={run}
      plan={plan}
      selection={{ behavior: 'denied' }}
      facts={attachResults(plan.obligations, assessment.cells)}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('Pass · Verified refusal')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Suspended check' }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'suspended', run.id)
})

function namedMatrix(intent?: CellIntent, column = 'behavior:denied'): SpecMatrix {
  return {
    key: 'access',
    name: 'Access control',
    description: '',
    dimensions: ['mode'],
    values: {},
    columns: [column],
    variants: [{ config: { mode: 'safe' }, cells: intent ? { [column]: intent } : {} }],
  }
}

const cell = { matrix: 'access', behavior: 'denied', configuration: { mode: 'safe' } }

it('shows only the command for the inspected behavior and variant before and after a run', () => {
  const run = preparedRun()
  const { plan, assessment } = run
  const first = plan.definition.cases[0].steps[0]
  first.task = {
    kind: 'command_map',
    routes: [
      { command: 'read-fast', when: { mode: ['fast'] } },
      { command: 'read-safe', when: { mode: ['safe'] } },
    ],
  }
  plan.definition.cases[0].steps.push({
    ...first,
    key: 'unrelated',
    behaviors: ['other'],
    task: { kind: 'command', command: 'unrelated-binding' },
  })
  plan.definition.matrices = [namedMatrix('required')]
  const props = { plan, selection: cell, close: vi.fn(), edit: vi.fn() }
  const view = render(<Inspector {...props} matrix={namedMatrix('off')} facts={[]} />)
  expect(screen.getByText('Unticked')).toBeTruthy()
  expect(screen.getByText('read-safe')).toBeTruthy()
  expect(screen.queryByText(/read-fast|unrelated-binding/)).toBeNull()
  view.rerender(
    <Inspector {...props} run={run} facts={attachResults(plan.obligations, assessment.cells)} />,
  )
  expect(screen.getByText('Pass · Verified refusal')).toBeTruthy()
  expect(screen.getByText('read-safe')).toBeTruthy()
  expect(screen.queryByText(/read-fast|unrelated-binding/)).toBeNull()
})

it('explains an unticked cell and links the applicable rules and cases without a plan', async () => {
  const user = userEvent.setup()
  const { plan } = preparedRun()
  plan.definition.matrices = [namedMatrix('off')]
  plan.assignments = []
  plan.obligations = []
  const test = plan.definition.cases[0]
  plan.definition.cases.push(
    { ...test, key: 'frozen', name: 'Review later', disabled: true },
    { ...test, key: 'other', name: 'Other mode', when: { mode: ['fast'] } },
  )
  const edit = vi.fn()
  const close = vi.fn()
  render(<Inspector plan={plan} selection={cell} facts={[]} close={close} edit={edit} />)
  expect(screen.getByText('Unticked')).toBeTruthy()
  expect(screen.getByText('Exit code equals "1"')).toBeTruthy()
  expect(screen.getByText('Enabled')).toBeTruthy()
  expect(screen.getByText('Disabled')).toBeTruthy()
  expect(screen.queryByText('Other mode')).toBeNull()
  expect(screen.queryByText('Mapped')).toBeNull()
  await user.click(screen.getByRole('button', { name: 'Review later' }))
  expect(workspace.navigate).toHaveBeenCalledWith('cases', 'frozen', undefined)
  await user.click(screen.getByRole('button', { name: 'Edit expected behavior' }))
  expect(edit).toHaveBeenCalledWith({ section: 'behaviors', value: plan.definition.behaviors[0] })
  await user.click(screen.getByRole('button', { name: 'Ask in chat' }))
  expect(pick).toHaveBeenCalledWith({
    target_id: 'target',
    revision: 6,
    page: 'matrix',
    kind: 'cell',
    key: 'access',
    config: cell.configuration,
    column: 'behavior:denied',
    from: 'off',
    dirty: false,
  })
  expect(close).toHaveBeenCalledOnce()
})

it('pins a grouped action with saved intent, draft state and frozen run identity', async () => {
  const user = userEvent.setup()
  const run = preparedRun()
  run.plan.definition.matrices = [namedMatrix('required', 'action:read')]
  const props = { plan: run.plan, selection: cell, facts: [], close: vi.fn(), edit: vi.fn() }
  const view = render(<Inspector {...props} matrix={namedMatrix('off', 'action:read')} />)
  const ask = () => user.click(screen.getByRole('button', { name: 'Ask in chat' }))
  const focus = {
    kind: 'cell',
    key: 'access',
    column: 'action:read',
    config: cell.configuration,
    from: 'required',
  }
  await ask()
  expect(pick).toHaveBeenCalledWith(expect.objectContaining({ ...focus, dirty: true }))
  view.rerender(<Inspector {...props} run={run} />)
  await ask()
  expect(pick).toHaveBeenLastCalledWith(
    expect.objectContaining({ ...focus, dirty: false, run_id: run.id, revision: 6 }),
  )
})

it('retains a column as a text reference without guessing a row', async () => {
  const { plan } = preparedRun()
  plan.definition.matrices = [namedMatrix('off')]
  const close = vi.fn()
  render(
    <Inspector
      plan={plan}
      selection={{ matrix: 'access', behavior: 'denied' }}
      facts={[]}
      close={close}
      edit={vi.fn()}
    />,
  )
  await userEvent.click(screen.getByRole('button', { name: 'Ask in chat' }))
  expect(pick).not.toHaveBeenCalled()
  expect(workspace.ask).toHaveBeenCalledWith(
    expect.stringMatching(
      /Spec Matrix access.*Operation read.*Expected behavior denied.*All configurations/,
    ),
  )
  expect(close).toHaveBeenCalledOnce()
})

it('keeps shared results out of unticked or inapplicable cells, including action groups', () => {
  const run = preparedRun()
  const { plan, assessment } = run
  const facts = attachResults(plan.obligations, assessment.cells)
  const execute = (intent?: CellIntent) => {
    plan.definition.matrices = [
      namedMatrix(intent, 'action:read'),
      { ...namedMatrix('required'), key: 'elsewhere' },
    ]
    return (
      <Inspector
        run={run}
        plan={plan}
        selection={cell}
        facts={facts}
        close={vi.fn()}
        edit={vi.fn()}
      />
    )
  }
  const view = render(execute('off'))
  expect(screen.getByText('Unticked')).toBeTruthy()
  expect(screen.queryByText('Pass · Verified refusal')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Open job' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Edit expected behavior' })).toBeNull()
  view.rerender(execute())
  expect(screen.getByText('Undecided')).toBeTruthy()
  view.rerender(execute('not_applicable'))
  expect(screen.getByText('Not applicable')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Private resource' })).toBeNull()
  view.rerender(execute('required'))
  expect(screen.getByText('Pass · Verified refusal')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Open job' })).toBeTruthy()
})

it('limits a column to its matrix rows and respects staged edits', () => {
  const { plan } = preparedRun()
  plan.definition.matrices = [namedMatrix('required')]
  const fact = plan.obligations[0]
  const facts = [
    fact,
    { ...fact, key: 'other', config: { mode: 'safe', platform: 'extra' } },
    { ...fact, key: 'absent', config: { mode: 'fast' } },
  ]
  const props = {
    plan,
    facts,
    selection: { matrix: 'access', behavior: 'denied' },
    close: vi.fn(),
    edit: vi.fn(),
  }
  const view = render(<Inspector {...props} />)
  expect(screen.getByText('1 mapped')).toBeTruthy()
  expect(screen.queryByText(/extra|fast/)).toBeNull()
  view.rerender(<Inspector {...props} matrix={namedMatrix('off')} />)
  expect(screen.getByText(/Unsaved matrix edits/)).toBeTruthy()
  expect(screen.getByText('Unticked')).toBeTruthy()
  expect(screen.queryByText('1 mapped')).toBeNull()
})

it('isolates explicit gaps from overlapping action columns', () => {
  const { plan } = preparedRun()
  const rule = plan.definition.behaviors[0]
  plan.definition.behaviors.push(
    { ...rule, key: 'fast', name: 'Fast only', when: { mode: ['fast'] } },
    { ...rule, key: 'unused', name: 'Unused', expectation: 'not_applicable' },
  )
  plan.definition.matrices = [
    namedMatrix('required', 'action:read'),
    ...['fast', 'unused'].map((key) => ({ ...namedMatrix('required', 'behavior:' + key), key })),
  ]
  for (const key of ['fast', 'unused']) {
    plan.obligations.push({
      ...plan.obligations[0],
      behavior: key,
      key,
      disposition: 'unspecified',
      checks: [],
    })
  }
  const props = { plan, facts: plan.obligations, close: vi.fn(), edit: vi.fn() }
  const view = render(
    <Inspector
      {...props}
      selection={{ matrix: 'access', action: 'read', configuration: cell.configuration }}
    />,
  )
  expect(screen.getByText('Mapped')).toBeTruthy()
  expect(screen.queryByText(/Fast only|Unused|Unspecified/)).toBeNull()
  for (const key of ['fast', 'unused']) {
    view.rerender(<Inspector {...props} selection={{ ...cell, behavior: key, matrix: key }} />)
    expect(screen.getByText('Unspecified')).toBeTruthy()
  }
})

it('leads with direct cell evidence and keeps the frozen rule available on demand', async () => {
  const user = userEvent.setup()
  const run = preparedRun()
  const { plan, assessment } = run
  plan.definition.matrices = [namedMatrix('required')]
  assessment.checks[0].attempt_id = 'attempt'
  render(
    <Inspector
      plan={plan}
      run={run}
      selection={cell}
      facts={attachResults(plan.obligations, assessment.cells)}
      close={vi.fn()}
      edit={vi.fn()}
    />,
  )
  expect(screen.getByText('Denies access')).toBeTruthy()
  expect(screen.queryByText('1 pass')).toBeNull()
  expect(screen.getByText('Observed')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Step logs' })).toBeTruthy()
  const summary = screen.getByText('Operation and rule details')
  const details = screen.getByText('Origin').closest('details')
  expect(details?.open).toBe(false)
  await user.click(summary)
  expect(details?.open).toBe(true)
  expect(screen.getByRole('heading', { name: 'Read' })).toBeTruthy()
})

it('can define the first applicable behavior for an unticked action', async () => {
  const user = userEvent.setup()
  const { plan } = preparedRun()
  plan.definition.matrices = [namedMatrix('off', 'action:read')]
  plan.definition.behaviors[0].when = { mode: ['fast'] }
  const edit = vi.fn()
  render(
    <Inspector
      plan={plan}
      selection={{ matrix: 'access', action: 'read', configuration: cell.configuration }}
      facts={[]}
      close={vi.fn()}
      edit={edit}
    />,
  )
  expect(screen.queryByText('Denies access')).toBeNull()
  await user.click(
    screen.getByRole('button', { name: 'Add expected behavior for this configuration' }),
  )
  expect(edit).toHaveBeenCalledWith({
    section: 'behaviors',
    creating: true,
    value: expect.objectContaining({ action: 'read', when: { mode: ['safe'] } }),
  })
})
