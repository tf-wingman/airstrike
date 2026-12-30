// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { ResultsPage } from './index'
import { sample, summary, workspace } from './tests/sample'

const pick = vi.fn()
vi.mock('../../shell/chatDock', () => ({ useChatDock: () => ({ pick }) }))

afterEach(cleanup)

it('keeps an explicitly linked older assessment selected as comparison history expands', async () => {
  const current = sample()
  const older = sample('older')
  const ctx = workspace(current, {
    route: { page: 'results', targetId: current.target_id, id: older.id },
    hasOlderRuns: true,
    loadOlderRuns: vi.fn(),
  })
  ctx.api.run = vi.fn().mockResolvedValue(older)
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ResultsPage />
    </WorkspaceContext.Provider>,
  )
  await screen.findByText('1 / 1 selected obligations')
  expect((screen.getByLabelText('Run') as HTMLSelectElement).value).toBe(older.id)
  fireEvent.click(screen.getByRole('button', { name: 'Load older runs' }))
  expect(ctx.loadOlderRuns).toHaveBeenCalledOnce()
  expect(ctx.navigate).not.toHaveBeenCalled()
})

it('starts on the latest assessment and opens the contributing check, job and exact matrix cell', async () => {
  const run = sample()
  const ctx = workspace(run, { route: { page: 'results', targetId: run.target_id } })
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ResultsPage />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText('1 / 1 selected obligations')).toBeTruthy()
  expect(screen.getByText('Provisional')).toBeTruthy()
  expect(screen.getByText('0 / 1 evaluated obligations')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: /Acknowledge request/ }))
  const drawer = within(screen.getByRole('dialog'))
  expect(drawer.getByText('Expectation contradicted')).toBeTruthy()
  expect(drawer.getByRole('link', { name: 'Job job' }).getAttribute('href')).toBe(
    '#/targets/project/runs/first-run/job',
  )
  fireEvent.click(drawer.getByText('Observation and evidence'))
  expect(drawer.getByText('Exit 0')).toBeTruthy()
  fireEvent.click(drawer.getByRole('button', { name: 'Matrix cell' }))
  expect(ctx.navigate).toHaveBeenCalledWith(
    'matrix',
    run.id,
    JSON.stringify({ behavior: 'ack', configuration: { os: 'test' } }),
  )
  expect(ctx.ask).not.toHaveBeenCalled()
})

it('shows baseline-specific evidence and preserves both run IDs when switching direction', async () => {
  const current = sample()
  const baseline = sample('baseline')
  baseline.assessment.cells[0].verdict = 'pass'
  baseline.assessment.checks[0].reason = 'Earlier observation'
  const ctx = workspace(current, {
    route: { page: 'results', targetId: current.target_id, id: current.id, sub: baseline.id },
    runs: [summary(current), summary(baseline)],
  })
  ctx.api.run = vi.fn().mockResolvedValue(baseline)
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ResultsPage />
    </WorkspaceContext.Provider>,
  )
  await screen.findByText('1 changed since baseline', { exact: false })
  fireEvent.change(screen.getByLabelText('Filter by change'), { target: { value: 'decision' } })
  fireEvent.click(screen.getByRole('button', { name: /Acknowledge request/ }))
  const drawer = within(screen.getByRole('dialog'))
  fireEvent.click(drawer.getByRole('button', { name: 'Baseline' }))
  expect(drawer.getByText('Earlier observation')).toBeTruthy()
  expect(drawer.getByRole('link', { name: 'Job job' }).getAttribute('href')).toBe(
    '#/targets/project/runs/baseline/job',
  )
  fireEvent.click(drawer.getByRole('button', { name: 'Done' }))
  fireEvent.click(screen.getByRole('button', { name: 'Swap runs' }))
  expect(ctx.navigate).toHaveBeenCalledWith('results', baseline.id, current.id)
})

it('attaches only the selected baseline result identifiers and closes the evidence drawer', async () => {
  const current = sample()
  const baseline = sample('baseline')
  baseline.jobs[0].id = 'older-job'
  const ctx = workspace(current, {
    revision: 8,
    route: { page: 'results', targetId: current.target_id, id: current.id, sub: baseline.id },
    runs: [summary(current), summary(baseline)],
  })
  ctx.api.run = vi.fn().mockResolvedValue(baseline)
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ResultsPage />
    </WorkspaceContext.Provider>,
  )
  await screen.findByLabelText('Filter by change')
  fireEvent.click(screen.getByRole('button', { name: /Acknowledge request/ }))
  const drawer = within(screen.getByRole('dialog'))
  fireEvent.click(drawer.getByRole('button', { name: 'Baseline' }))
  fireEvent.click(drawer.getByRole('button', { name: 'Ask in chat' }))
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(pick).toHaveBeenCalledExactlyOnceWith({
    target_id: current.target_id,
    revision: 8,
    page: 'results',
    kind: 'result',
    key: baseline.plan.obligations[0].key,
    run_id: baseline.id,
    job_id: 'older-job',
    config: {},
    column: '',
    dirty: false,
  })
})

it('does not manufacture a verdict for missing coverage', () => {
  const run = sample()
  run.plan.obligations[0].disposition = 'missing'
  run.plan.obligations[0].reason = 'No matching case'
  run.assessment.cells = []
  run.assessment.checks = []
  run.assessment.counts.fail = 0
  run.assessment.coverage = { ...run.assessment.coverage, evaluated: 0, selected: 0, missing: 1 }
  render(
    <WorkspaceContext.Provider value={workspace(run)}>
      <ResultsPage />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText('No selection')).toBeTruthy()
  expect(screen.queryByText('Provisional')).toBeNull()
  expect(screen.getByText('No matching case')).toBeTruthy()
  expect(screen.queryByText('Fail')).toBeNull()
})

it('identifies provisional refusals and isolates them from other obligations', () => {
  const run = sample()
  run.plan.definition.behaviors[0].expectation = 'refuse'
  run.assessment.cells[0].verdict = 'pass'
  run.plan.obligations.push({
    ...run.plan.obligations[0],
    key: 'other',
    disposition: 'missing',
    reason: 'No matching case',
  })
  render(
    <WorkspaceContext.Provider value={workspace(run)}>
      <ResultsPage />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText('No matching case')).toBeTruthy()
  fireEvent.change(screen.getByLabelText('Filter by result'), { target: { value: 'provisional' } })
  expect(screen.queryByText('No matching case')).toBeNull()
  expect(screen.getByText('Provisional grade')).toBeTruthy()
  expect(screen.getByText('Verified refusal')).toBeTruthy()
})
