// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import { WorkflowView, type Workflow } from './Workflow'
import { product as currentProduct, flow } from './test/fixture'

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

const product = { ...currentProduct, source_revision: flow.source_revision, targets: flow.settings.targets }
const props = {
  product, readOnly: false, onDirty: vi.fn(), open: vi.fn(), navigate: vi.fn(), onSaved: vi.fn(),
}

it('starts only after a user action and reuses the request ID on an uncertain response', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockRejectedValueOnce(new Error('Disconnected')).mockResolvedValueOnce(flow)
  render(<WorkflowView {...props} />)
  expect(post).not.toHaveBeenCalled()
  const start = () => user.click(screen.getByRole('button', { name: 'Start assessment' }))
  await start()
  await user.type(screen.getByRole('textbox'), 'Review limits')
  await start()
  expect(screen.getByRole('alert').textContent).toBe('Disconnected')
  await start()
  expect(post).toHaveBeenCalledTimes(2)
  expect(post.mock.calls[1]).toEqual(post.mock.calls[0])
  expect(post).toHaveBeenCalledWith('/api/projects/docs/workflows', {
    instruction: 'Review limits', request_id: expect.any(String),
  })
})

it('shows the saved inputs and approves only the current assignment', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  render(<WorkflowView {...props} flow={flow} />)
  await user.click(screen.getByText('Assessment inputs and budget'))
  expect(screen.getByText('source-saved')).toBeTruthy()
  expect(screen.getByText('previous')).toBeTruthy()
  await user.click(screen.getByText('Product behavior'))
  expect(props.open).toHaveBeenCalledWith('operations', 'new-head')
  const approve = () => user.click(screen.getByRole('button', { name: 'Approve and start' }))
  await approve()
  await approve()
  expect(post).toHaveBeenCalledOnce()
  expect(post).toHaveBeenCalledWith('/api/projects/docs/workflows/first/control', {
    action: 'approve', stage: 'scope', assignment_id: 'assignment', instruction: '', base: 'new-head',
  })
})

it('requires fresh review if the checkout changed while the user edited approval instructions', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const { rerender } = render(<WorkflowView {...props} flow={flow} />)
  await user.click(screen.getByText('Approve and start'))
  await user.type(screen.getByRole('textbox'), 'Check release')
  rerender(<WorkflowView {...props} product={{ ...product, head: 'later' }} flow={flow} />)
  await user.click(screen.getByRole('button', { name: 'Approve and start' }))
  expect(screen.getByDisplayValue('Check release')).toBeTruthy()
  expect(screen.getByRole('alert')).toBeTruthy()
  expect(post).not.toHaveBeenCalled()
})

function running(turns: string[]): Workflow {
  return {
    ...flow, status: 'running',
    stages: [{ ...flow.stages[0], status: 'running', active_turns: turns }],
  }
}

it('prevents changing inputs while a dependent stage runs and keeps the inventories independent', () => {
  const current = running(['one'])
  current.stages = (['understand', 'inspect', 'scope', 'describe'] as const).map(stage => ({
    ...flow.stages[0], id: stage, stage, status: stage === 'describe' ? 'running' : 'completed',
  }))
  const { rerender } = render(<WorkflowView {...props} flow={current} />)
  const changes = () => screen.getAllByRole('button', { name: 'Request changes' })
  expect(changes()).toHaveLength(3)
  for (const button of changes()) {
    expect(button.hasAttribute('disabled')).toBe(true)
    expect(button.title).toContain('Describe cases')
  }
  expect(screen.getByRole('button', { name: 'Stop stage' }).hasAttribute('disabled')).toBe(false)

  const [understand, inspect] = current.stages
  rerender(<WorkflowView {...props} flow={{ ...current, stages: [understand, { ...inspect, status: 'running' }] }} />)
  expect(changes()[0].hasAttribute('disabled')).toBe(false)
  rerender(<WorkflowView {...props} flow={{ ...current, stages: [{ ...understand, status: 'running' }, inspect] }} />)
  expect(changes()[0].hasAttribute('disabled')).toBe(false)
})

it('keeps an open change request while a later stage uses its inputs', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const scope = { ...flow.stages[0], status: 'completed' as const }
  const ready = { ...flow, stages: [scope] }
  const { rerender } = render(<WorkflowView {...props} flow={ready} />)
  const changes = () => screen.getByRole('button', { name: 'Request changes' })
  await user.click(changes())
  await user.type(screen.getByRole('textbox'), 'Cover retry')
  const active = running(['one'])
  active.stages = [scope, { ...active.stages[0], id: 'writing', stage: 'describe' }]
  rerender(<WorkflowView {...props} flow={active} />)
  expect(screen.getByRole('alert').textContent).toContain('Describe cases')
  await user.click(changes())
  expect(post).not.toHaveBeenCalled()
  rerender(<WorkflowView {...props} flow={ready} />)
  expect(screen.getByDisplayValue('Cover retry')).toBeTruthy()
  await user.click(changes())
  expect(post).toHaveBeenCalledOnce()
})

it.each([
  ['scope', 'Reassess scope', 'existing evidence and matching decisions'],
  ['describe', 'Retry missing descriptions', 'Procedure links can change'],
  ['implement', 'Retry missing tests', 'keeps valid test bindings'],
] as const)('confirms a second pass on %s without new instructions', async (stage, label, detail) => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const item = { ...flow.stages[0], stage, status: 'completed' as const, gaps: ['Gap'],
    instruction: stage === 'scope' ? 'Check limits' : '' }
  render(<WorkflowView {...props} flow={{ ...flow, stages: [item] }} />)
  const retry = () => user.click(screen.getByRole('button', { name: label }))
  await retry()
  expect(post).not.toHaveBeenCalled()
  expect(screen.getByText(/Dependent stages will reopen/).textContent).toContain(detail)
  expect(screen.queryByRole('textbox')).toBeNull()
  await retry()
  expect(post).toHaveBeenCalledWith('/api/projects/docs/workflows/first/control', {
    action: 'retry', stage, instruction: '', assignment_id: item.id, base: product.head,
  })
})

it('keeps completed work visible when there is no budget for another pass', () => {
  const item = { ...flow.stages[0], status: 'completed' as const, gaps: ['Gap'], revision: 'first-plan' }
  render(<WorkflowView {...props} flow={{ ...flow, turns: flow.budget.max_agent_turns, stages: [item] }} />)
  expect(screen.getByText(/The agent budget is spent/)).toBeTruthy()
  for (const name of ['Reassess scope', 'Request changes']) {
    expect(screen.getByRole('button', { name }).hasAttribute('disabled')).toBe(true)
  }
  for (const name of ['New assessment', 'Saved output · first-plan']) {
    expect(screen.getByRole('button', { name }).hasAttribute('disabled')).toBe(false)
  }
})

it.each([
  ['describe', 'Retry missing descriptions', { notes: 'New limits' }],
  ['implement', 'Retry missing tests', { budget: { ...product.budget, max_cases: 6 } }],
] as const)('blocks retries for %s when settings change during confirmation', async (stage, label, change) => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const item = { ...flow.stages[0], stage, status: 'completed' as const, gaps: ['Gap'], revision: 'saved' }
  const ready = { ...flow, stages: [item] }
  const { rerender } = render(<WorkflowView {...props} flow={ready} />)
  const retry = () => screen.getByRole('button', { name: label })
  await user.click(retry())
  rerender(<WorkflowView {...props} product={{ ...product, ...change }} flow={ready} />)
  expect(screen.getByRole('alert').textContent).toContain('settings changed')
  await user.click(retry())
  expect(post).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Cancel' }))
  expect(screen.getByText(/settings changed.*new assessment/)).toBeTruthy()
  expect(retry().hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('button', { name: 'Request changes' }).hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('button', { name: 'New assessment' }).hasAttribute('disabled')).toBe(false)
  expect(screen.getByRole('button', { name: 'Saved output · saved' }).hasAttribute('disabled')).toBe(false)
})

it('allows report maintenance when only the source revision changed', () => {
  const stages = [
    { ...flow.stages[0], stage: 'describe' as const, status: 'completed' as const, gaps: ['Gap'] },
    { ...flow.stages[0], stage: 'implement' as const, status: 'completed' as const, gaps: ['Gap'] },
    { ...flow.stages[0], stage: 'maintain' as const, status: 'failed' as const },
  ]
  const changed = { ...product, source_revision: 'later' }
  const { rerender } = render(<WorkflowView {...props} product={changed} flow={{ ...flow, stages }} />)
  expect(screen.getByText(/source revision changed.*new assessment/)).toBeTruthy()
  for (const name of ['Retry missing descriptions', 'Retry missing tests']) {
    expect(screen.getByRole('button', { name }).hasAttribute('disabled')).toBe(true)
  }
  const maintenance = () => screen.getByRole('button', { name: 'Retry stage' })
  expect(maintenance().hasAttribute('disabled')).toBe(false)
  rerender(<WorkflowView {...props} product={{ ...changed, targets: [] }} flow={{ ...flow, stages }} />)
  expect(maintenance().hasAttribute('disabled')).toBe(true)
})

it('preserves approval instructions while the source checkout is unavailable', async () => {
  const user = userEvent.setup()
  const { rerender } = render(<WorkflowView {...props} flow={flow} />)
  const approve = () => screen.getByRole('button', { name: 'Approve and start' })
  await user.click(approve())
  await user.type(screen.getByRole('textbox'), 'Check limits')
  rerender(<WorkflowView {...props} product={{ ...product, source_revision: '' }} flow={flow} />)
  expect(screen.getByRole('alert').textContent).toContain('Restore the source checkout')
  expect(approve().hasAttribute('disabled')).toBe(true)
  rerender(<WorkflowView {...props} flow={flow} />)
  expect(screen.getByDisplayValue('Check limits')).toBeTruthy()
  expect(approve().hasAttribute('disabled')).toBe(false)
})

it('allows stopping a running stage even after its inputs change', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const active = running(['one'])
  render(<WorkflowView {...props} product={currentProduct} flow={active} />)
  expect(screen.getByRole('button', { name: 'Send guidance' }).hasAttribute('disabled')).toBe(true)
  const stop = () => user.click(screen.getByRole('button', { name: 'Stop stage' }))
  await stop()
  await stop()
  expect(post).toHaveBeenCalledOnce()
})

it('limits second passes to eligible gaps and preserves ordinary retry instructions', async () => {
  const user = userEvent.setup()
  const previous = (['understand', 'inspect', 'scope', 'describe', 'implement', 'maintain'] as const).map(stage => ({
    ...flow.stages[0], stage, status: 'completed' as const, gaps: stage === 'scope' ? [] : ['Gap'], instruction: 'Revise',
  }))
  const { rerender } = render(<WorkflowView {...props} flow={{ ...flow, stages: previous }} />)
  expect(screen.queryByRole('button', { name: /Reassess|Retry/ })).toBeNull()
  rerender(<WorkflowView {...props} flow={{ ...flow, stages: [{ ...previous[3], status: 'failed' }] }} />)
  await user.click(screen.getByRole('button', { name: 'Retry stage' }))
  expect(screen.getByRole('textbox')).toBeTruthy()
})

it('blocks a second pass during dependent work and rejects stale confirmation', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const scope = { ...flow.stages[0], status: 'completed' as const, gaps: ['Gap'] }
  const ready = { ...flow, stages: [scope] }
  const active = running(['one'])
  active.stages = [scope, { ...active.stages[0], id: 'writing', stage: 'describe' }]
  const { rerender } = render(<WorkflowView {...props} flow={active} />)
  const retry = () => screen.getByRole('button', { name: 'Reassess scope' })
  expect(retry().hasAttribute('disabled')).toBe(true)
  rerender(<WorkflowView {...props} flow={ready} />)
  await user.click(retry())
  rerender(<WorkflowView {...props} product={{ ...product, head: 'later' }} flow={ready} />)
  await user.click(retry())
  expect(screen.getByRole('alert').textContent).toContain('assignment changed')
  expect(post).not.toHaveBeenCalled()
})

it('shows ongoing parallel work while the ordered progress count is unchanged', () => {
  const stage = running(['one', 'two'])
  Object.assign(stage.stages[0], { completed: 1, spent: 5, allowance: 12 })
  const { rerender } = render(<WorkflowView {...props} flow={stage} />)
  expect(screen.getByText('2 active agents · 5 of 12 stage turns used')).toBeTruthy()
  expect(screen.getByText('Planning batches processed · 1 of 3')).toBeTruthy()
  Object.assign(stage.stages[0], { active_turns: ['three'], spent: 6 })
  rerender(<WorkflowView {...props} flow={stage} />)
  expect(screen.getByText('1 active agent · 6 of 12 stage turns used')).toBeTruthy()
  expect(screen.getByText('Planning batches processed · 1 of 3')).toBeTruthy()
})

it('distinguishes processed case families from a finished procedure review', () => {
  const stage = running(['review'])
  Object.assign(stage.stages[0], { stage: 'describe', completed: 3, message: 'Link procedures.' })
  render(<WorkflowView {...props} flow={stage} />)
  expect(screen.getByText('Case families processed · 3 of 3')).toBeTruthy()
  expect(screen.getByRole('progressbar', { name: 'Describe cases · Case families processed' })).toBeTruthy()
  expect(screen.getByText('Live update · Link procedures.')).toBeTruthy()
})

it('never redirects steering to a new turn and preserves the draft', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  const { rerender } = render(<WorkflowView {...props} flow={running(['first'])} />)
  await user.click(screen.getByText('Send guidance'))
  await user.type(screen.getByRole('textbox'), 'Keep a real reader')
  rerender(<WorkflowView {...props} flow={running(['later'])} />)
  expect(screen.getByRole('alert').textContent).toContain('assignment changed')
  expect(screen.getByDisplayValue('Keep a real reader')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Send guidance' }))
  expect(post).not.toHaveBeenCalled()
})

it('sends all visible active turn IDs with the guidance', async () => {
  const user = userEvent.setup()
  const post = vi.spyOn(api, 'post').mockResolvedValue(flow)
  render(<WorkflowView {...props} flow={running(['one', 'two'])} />)
  await user.click(screen.getByText('Send guidance'))
  await user.type(screen.getByRole('textbox'), 'Record the overflow')
  await user.click(screen.getByRole('button', { name: 'Send guidance' }))
  expect(post).toHaveBeenCalledWith('/api/projects/docs/workflows/first/control', {
    action: 'steer', stage: 'scope', assignment_id: 'assignment',
    instruction: 'Record the overflow', active_turns: ['one', 'two'],
  })
})

it('displays historical stages without offering approval or retry', () => {
  render(<WorkflowView {...props} flow={flow} readOnly />)
  expect(screen.getByText('Waiting for approval')).toBeTruthy()
  expect(screen.queryByText('Approve and start')).toBeNull()
  expect(screen.queryByText('Retry stage')).toBeNull()
})

it('keeps failed item diagnostics available after a stage completes', async () => {
  const user = userEvent.setup()
  const gap = 'Save case failed. No supported observation.'
  render(<WorkflowView {...props} flow={{
    ...flow, status: 'completed',
    stages: [{ ...flow.stages[0], status: 'completed', completed: 3, gaps: [gap] }],
  }} />)
  expect(screen.getByText('Complete')).toBeTruthy()
  await user.click(screen.getByText('Gaps and notes · 1'))
  expect(screen.getByText(gap).closest('details')?.open).toBe(true)
})

it('keeps a large stage note search in place across progress updates', async () => {
  const user = userEvent.setup()
  const gaps = Array.from({ length: 515 }, (_, i) => 'Unresolved item ' + i)
  const current = running(['first'])
  const update = (completed: number) => ({
    ...current, stages: [{ ...current.stages[0], completed, gaps: [...gaps] }],
  })
  const view = render(<WorkflowView {...props} flow={update(1)}/>)
  const notes = screen.getByText('Gaps and notes · 515')
  expect(notes.closest('details')?.querySelectorAll('li')).toHaveLength(30)
  await user.click(notes)
  await user.type(screen.getByRole('searchbox'), 'item 514')
  view.rerender(<WorkflowView {...props} flow={update(2)}/>)
  expect(screen.getByText('Unresolved item 514')).toBeTruthy()
  expect(screen.queryByText('Unresolved item 0')).toBeNull()
  expect(notes.closest('details')?.open).toBe(true)
})

it('previews current limits and stage choices before replacing the latest workflow', async () => {
  const user = userEvent.setup()
  const profile = {
    user: 'local', theme: 'material-light' as const,
    workflow: { understand: true, inspect: true, scope: false, describe: true, implement: true, maintain: false },
  }
  render(<WorkflowView {...props} product={currentProduct} flow={flow} profile={profile} />)
  const trigger = screen.getByRole('button', { name: 'New assessment' })
  await user.click(trigger)
  expect(screen.getByText(/previous workflow read-only/)).toBeTruthy()
  expect(screen.getAllByText('Wait for me')).toHaveLength(2)
  expect(screen.getByText('source-head')).toBeTruthy()
  expect(screen.queryByText('source-saved')).toBeNull()
  await user.click(screen.getByText('Cancel'))
  expect(screen.getByText('source-saved')).toBeTruthy()
})
