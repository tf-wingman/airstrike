// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { RunsPage } from './index'
import { sample, summary, workspace } from './tests/sample'

afterEach(cleanup)

describe('Runs workspace', () => {
  it('shows the matrix name saved with the run when the Target has changed', () => {
    const run = sample()
    run.plan.scope.matrix = 'requests'
    run.plan.definition.matrices = [
      {
        key: 'requests',
        name: 'Original request lifecycle',
        description: '',
        columns: ['action:send'],
        dimensions: ['os'],
        values: {},
        variants: [{ config: { os: 'test' }, cells: { 'action:send': 'required' } }],
      },
    ]
    const context = workspace(run)
    context.snapshot.definition = { ...run.plan.definition, matrices: [] }
    render(
      <WorkspaceContext.Provider value={context}>
        <RunsPage />
      </WorkspaceContext.Provider>,
    )
    fireEvent.click(screen.getByText(/Frozen plan · revision/))
    expect(screen.getByText('Spec matrix').nextElementSibling?.textContent).toBe(
      'Original request lifecycle',
    )
  })

  it('limits search to loaded history while keeping older open runs reachable', () => {
    const run = sample()
    const context = workspace(run, {
      route: { page: 'runs', targetId: run.target_id },
      openRuns: [
        {
          ...summary(run),
          id: 'old',
          actor: 'Paused operator',
          status: 'stopped',
          finished_at: null,
        },
      ],
      hasOlderRuns: true,
      loadOlderRuns: vi.fn(),
    })
    render(
      <WorkspaceContext.Provider value={context}>
        <RunsPage />
      </WorkspaceContext.Provider>,
    )
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'different' } })
    expect(screen.getByText('No matches in loaded runs')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Load older runs' }))
    expect(context.loadOlderRuns).toHaveBeenCalledOnce()
    fireEvent.click(screen.getByRole('button', { name: 'View all open runs' }))
    expect(screen.getByRole('link', { name: /Paused operator/ }).getAttribute('href')).toBe(
      '#/targets/project/runs/old',
    )
    expect(screen.queryByRole('button', { name: 'Load older runs' })).toBeNull()
  })

  it('uses the shared launch action and filters historical runs without losing scope', () => {
    const run = sample()
    const context = workspace(run, { route: { page: 'runs', targetId: run.target_id } })
    const { rerender } = render(
      <WorkspaceContext.Provider value={{ ...context, runs: [], latestRun: null }}>
        <RunsPage />
      </WorkspaceContext.Provider>,
    )
    expect(screen.getByText('No runs yet')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Start run' })).toBeNull()
    expect(screen.getByText(/Start a run for this Target/)).toBeTruthy()
    rerender(
      <WorkspaceContext.Provider value={context}>
        <RunsPage />
      </WorkspaceContext.Provider>,
    )
    expect(screen.getByRole('link', { name: /Campaign smoke/ }).getAttribute('href')).toBe(
      '#/targets/project/runs/first-run',
    )
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'different' } })
    expect(screen.getByText('No matching runs')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }))
    expect(screen.getByRole('table', { name: 'Run history' })).toBeTruthy()
  })

  it('shows job lifecycle and failing checks separately and follows run-scoped logs', async () => {
    const run = sample()
    const context = workspace(run)
    render(
      <WorkspaceContext.Provider value={context}>
        <RunsPage />
      </WorkspaceContext.Provider>,
    )
    expect(screen.getByText('1 fail')).toBeTruthy()
    expect(screen.getByText('Provisional')).toBeTruthy()
    expect(screen.getAllByText('Finished')).not.toHaveLength(0)
    expect(screen.getByRole('link', { name: /Request cycle/ }).getAttribute('href')).toBe(
      '#/targets/project/runs/first-run/job',
    )
    fireEvent.click(screen.getByRole('button', { name: 'Frozen matrix' }))
    expect(context.navigate).toHaveBeenCalledWith('matrix', run.id)
    fireEvent.click(screen.getByRole('button', { name: 'Results' }))
    expect(context.navigate).toHaveBeenCalledWith('results', run.id)
    fireEvent.click(screen.getByRole('button', { name: 'Run logs' }))
    await screen.findByText('No log entries recorded yet.')
    expect(context.api.logs).toHaveBeenCalledWith(
      run.id,
      expect.objectContaining({ job_id: undefined, attempt_id: undefined }),
      expect.any(AbortSignal),
    )
  })

  it('rejects job IDs outside the selected run and preserves filters between views', () => {
    const run = sample()
    const context = workspace(run)
    const view = (sub?: string) => (
      <WorkspaceContext.Provider value={{ ...context, route: { ...context.route, sub } }}>
        <RunsPage />
      </WorkspaceContext.Provider>
    )
    const { rerender } = render(view())
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'lab' } })
    rerender(view('job'))
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Request cycle')
    rerender(view('other'))
    expect(screen.getByText('Job unavailable')).toBeTruthy()
    rerender(view())
    expect((screen.getByRole('searchbox') as HTMLInputElement).value).toBe('lab')
  })
})
