// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { sample, summary, workspace } from '../execution/tests/sample'
import { newHost } from '../resources/records'
import { OverviewPage, comparisonFor } from './index'

afterEach(cleanup)

it('chooses the most recent finished run with the same scope', () => {
  const previous = summary(sample('base'))
  const latest = summary(sample('latest'))
  const changed = summary(sample('other'))
  changed.scope.host = 'other'
  const running = { ...latest, finished_at: null }
  expect(comparisonFor([latest, running, changed, previous])?.id).toBe('base')
  expect(comparisonFor([latest, changed])).toBeUndefined()
})

it('keeps the first run manual and offers the Host setup path', async () => {
  const user = userEvent.setup()
  const state = workspace(sample(), { latestRun: null, runs: [], isOwner: true })
  render(
    <WorkspaceContext.Provider value={state}>
      <OverviewPage />
    </WorkspaceContext.Provider>,
  )
  expect(state.launch).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: /Connect a test Host/ }))
  expect(state.navigate).toHaveBeenCalledWith('hosts', '~new')
})

it.each([
  [false, 'linux', 2],
  [true, 'windows', 2],
  [true, 'linux', 3],
] as const)(
  'checks enabled=%s and platform=%s before calling a Host ready',
  (enabled, platform, expected) => {
    const run = sample()
    run.plan.definition.hosts.push({
      ...newHost(),
      key: 'lab',
      binding: 'bench',
      platform: 'linux',
    })
    const state = workspace(run, {
      latestRun: null,
      runs: [],
      bindings: [
        {
          key: 'bench',
          name: 'Bench',
          transport: 'local',
          platform,
          architecture: '',
          browser: false,
          sandbox: false,
          commands: [],
          origins: [],
          enabled,
        },
      ],
    })
    render(
      <WorkspaceContext.Provider value={state}>
        <OverviewPage />
      </WorkspaceContext.Provider>,
    )
    expect(screen.getByText(expected + ' of 3 ready')).toBeTruthy()
  },
)

it('links a failed observation to the frozen matrix without posting a message', async () => {
  const state = workspace(sample())
  state.api.incidents = vi.fn().mockResolvedValue([])
  render(
    <WorkspaceContext.Provider value={state}>
      <OverviewPage />
    </WorkspaceContext.Provider>,
  )
  const observation = await screen.findByRole('link', { name: /Fail/ })
  expect(observation.getAttribute('href')).toContain('/matrix/first-run/')
  expect(observation.textContent).toContain('Mismatch')
  expect(screen.getByText('Provisional')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Frozen matrix' })).toBeTruthy()
  expect(state.ask).not.toHaveBeenCalled()
})

it('offers to load older comparisons when recent scopes differ', async () => {
  const user = userEvent.setup()
  const run = sample()
  const other = sample('other')
  other.plan.scope.campaign = 'different'
  const state = workspace(run, {
    runs: [summary(run), summary(other)],
    hasOlderRuns: true,
    loadOlderRuns: vi.fn(),
  })
  state.api.incidents = vi.fn().mockResolvedValue([])
  render(
    <WorkspaceContext.Provider value={state}>
      <OverviewPage />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText(/No completed comparison/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Load older runs' }))
  expect(state.loadOlderRuns).toHaveBeenCalledOnce()
})

it('flags tests left unrun after a run ends and escapes control characters in reasons', async () => {
  const run = sample()
  run.assessment.cells[0].verdict = 'not_run'
  run.assessment.cells[0].reason = 'Aborted\x1b[0m'
  const state = workspace(run)
  state.api.incidents = vi.fn().mockResolvedValue([])
  render(
    <WorkspaceContext.Provider value={state}>
      <OverviewPage />
    </WorkspaceContext.Provider>,
  )
  const gap = await screen.findByRole('link', { name: /Not run/ })
  expect(gap.textContent).toContain('Aborted\\x1b[0m')
})

it('distinguishes disabled cases from behaviors without any implementation in the working matrix', async () => {
  const state = workspace(sample())
  state.api.incidents = vi.fn().mockResolvedValue([])
  const definition = structuredClone(state.snapshot.definition)
  const next = { ...definition.behaviors[0], key: 'audit', name: 'Write receipt' }
  definition.behaviors.push(next, { ...next, key: 'check', name: 'Read receipt' })
  const disabled = structuredClone(definition.cases[0])
  disabled.key = 'inactive'
  disabled.disabled = true
  disabled.steps[0].behaviors = [next.key]
  definition.cases.push(disabled)
  state.snapshot = { ...state.snapshot, definition }
  render(
    <WorkspaceContext.Provider value={state}>
      <OverviewPage />
    </WorkspaceContext.Provider>,
  )
  const disabledLink = await screen.findByRole('link', {
    name: /Disabled cases only.*Write receipt/,
  })
  expect(disabledLink.getAttribute('href')).toBe('#/targets/project/matrix//audit')
  expect(disabledLink.textContent).toContain('Working matrix · 1 expected behavior')
  const gap = screen.getByRole('link', { name: /No linked case.*Read receipt/ })
  expect(gap.getAttribute('href')).toBe('#/targets/project/matrix//check')
  expect(screen.getByRole('link', { name: /Test Cases.*1 disabled/ })).toBeTruthy()
})

it('summarizes disabled combinations from the frozen plan without hiding actionable results', async () => {
  const run = sample()
  const definition = run.plan.definition
  const disabled = structuredClone(definition.cases[0])
  disabled.key = 'pending'
  disabled.disabled = true
  disabled.when = { os: ['linux'] }
  definition.cases.push(disabled)
  const missing = { ...run.plan.obligations[0], disposition: 'missing' as const, checks: [] }
  run.plan.obligations.unshift(
    ...Array.from({ length: 5 }, (_, i) => ({
      ...missing,
      key: 'pending-' + i,
      config: { os: 'linux', mode: String(i) },
    })),
    { ...missing, key: 'unimplemented', config: { os: 'macos' } },
  )
  const state = workspace(run)
  state.snapshot = { ...state.snapshot, definition: sample().plan.definition }
  state.api.incidents = vi.fn().mockResolvedValue([])
  render(
    <WorkspaceContext.Provider value={state}>
      <OverviewPage />
    </WorkspaceContext.Provider>,
  )
  expect(await screen.findByRole('link', { name: /Fail.*Mismatch/ })).toBeTruthy()
  expect(screen.getByRole('link', { name: /Missing case.*os=macos/ })).toBeTruthy()
  expect(screen.getByText('This run omitted 5 combinations with a disabled case.')).toBeTruthy()
  expect(screen.queryByText(/Review all/)).toBeNull()
})
