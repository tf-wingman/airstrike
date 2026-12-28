// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Job, Run } from '../../generated'
import { WorkspaceContext, type Workspace } from '../../workspace'
import { Controls } from './controls'
import { sample, workspace } from './tests/sample'

const baseRun: Run = { ...sample('run'), revision: 5, status: 'running' }
baseRun.plan.revision = 2
const job: Job = { ...baseRun.jobs[0], status: 'running' }

function setup(run: Run, job?: Job, overrides?: Partial<Workspace>) {
  const control = vi.fn().mockResolvedValue(run)
  const navigate = vi.fn()
  const onUpdate = vi.fn()
  const refresh = vi.fn()
  const workspace = {
    target: { name: 'Project', revision: 2 },
    api: { control },
    canWrite: true,
    refresh,
    navigate,
    notice: vi.fn(),
    ...overrides,
  } as unknown as Workspace
  const ui = (revision: number) => (
    <WorkspaceContext.Provider value={workspace}>
      <Controls run={{ ...run, revision }} job={job} onUpdate={onUpdate} stale={false} />
    </WorkspaceContext.Provider>
  )
  const { rerender } = render(ui(run.revision))
  return { control, navigate, onUpdate, refresh, change: () => rerender(ui(run.revision + 1)) }
}

const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }))
const confirm = (name: string) => within(screen.getByRole('dialog')).getByRole('button', { name })

afterEach(cleanup)

describe('scoped execution commands', () => {
  it('stops a single job at the displayed revision and waits for acknowledgment', async () => {
    const { control, onUpdate } = setup(baseRun, job)
    click('Stop job')
    fireEvent.click(confirm('Stop job'))
    expect(control).toHaveBeenCalledWith(
      'run',
      { command: 'stop', revision: 5, job_id: 'job' },
      expect.any(AbortSignal),
    )
    expect(onUpdate).not.toHaveBeenCalled()
    await waitFor(() => expect(onUpdate).toHaveBeenCalledWith(baseRun))
  })

  it('does not let a stale resume override an intervening abort', () => {
    const { control, change } = setup({ ...baseRun, status: 'stopped' })
    click('Resume run')
    change()
    expect(screen.getByText(/The run changed/)).toBeTruthy()
    fireEvent.click(confirm('Resume run'))
    expect(control).not.toHaveBeenCalled()
  })

  it('opens a linked run and leaves the original result intact', async () => {
    const { control, navigate, onUpdate } = setup({ ...baseRun, status: 'finished' })
    control.mockResolvedValue({ ...baseRun, id: 'successor' })
    click('Run again')
    fireEvent.click(confirm('Run again'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('runs', 'successor'))
    expect(control.mock.calls[0][1]).toEqual({ command: 'rerun', revision: 5, job_id: null })
    expect(onUpdate).not.toHaveBeenCalled()
  })

  it('explains when an individual job cannot override a run-level stop', () => {
    setup({ ...baseRun, status: 'stopped' }, { ...job, status: 'stopped' })
    click('Job controls')
    expect(confirm('Start job').hasAttribute('disabled')).toBe(true)
    expect(confirm('Resume job').getAttribute('title')).toBe('Resume the run first.')
    expect(confirm('Abort job').hasAttribute('disabled')).toBe(false)
  })

  it('preserves individually held jobs when resuming a run', () => {
    setup({ ...baseRun, status: 'stopped', jobs: [{ ...job, status: 'stopped', held: true }] })
    click('Resume run')
    expect(screen.getByText(/Jobs paused individually will stay stopped/)).toBeTruthy()
  })

  it('distinguishes a permanent cutoff from a resumable pause', () => {
    const { control } = setup(baseRun, { ...job, status: 'stopping', cutoff: true })
    click('Job controls')
    expect(confirm('Resume job').getAttribute('title')).toBe('This job reached a permanent cutoff.')
    fireEvent.click(confirm('Start job'))
    expect(control).not.toHaveBeenCalled()
  })

  it('requires operator access', () => {
    const { control } = setup(baseRun, undefined, { canWrite: false })
    click('Run controls')
    fireEvent.click(confirm('Abort run'))
    expect(screen.getByText('Operator access is required.')).toBeTruthy()
    expect(control).not.toHaveBeenCalled()
  })

  it('identifies an archived Target separately from missing operator access', () => {
    const { target } = workspace(sample())
    const { control } = setup({ ...baseRun, status: 'finished' }, undefined, {
      target: { ...target, archived: true, access: 'owner' },
      canWrite: false,
    })
    click('Run controls')
    fireEvent.click(confirm('Run again'))
    expect(screen.getByText(/restore this archived Target/)).toBeTruthy()
    expect(control).not.toHaveBeenCalled()
  })

  it('distinguishes manual retries from automatic infrastructure recovery', () => {
    setup(baseRun, { ...job, status: 'error' })
    click('Retry job')
    expect(screen.getByText(/linked run for this job and its prerequisites/)).toBeTruthy()
  })

  it('reports rejected commands and reconciles state without optimistic changes', async () => {
    const { control, refresh, onUpdate } = setup(baseRun)
    control.mockRejectedValue(new Error('Revision conflict'))
    click('Run controls')
    fireEvent.click(confirm('Abort run'))
    fireEvent.click(confirm('Abort run'))
    await screen.findByText('Revision conflict')
    expect(refresh).toHaveBeenCalledOnce()
    expect(onUpdate).not.toHaveBeenCalled()
  })
})
