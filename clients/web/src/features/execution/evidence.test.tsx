// @vitest-environment jsdom
import { Blob as NodeBlob } from 'node:buffer'
import { webcrypto } from 'node:crypto'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { Check, Evidence, RunLogs } from './evidence'
import { sample, workspace } from './tests/sample'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('links a provisional check to exactly its job, attempt and step', async () => {
  const run = sample()
  const context = workspace(run)
  render(
    <WorkspaceContext.Provider value={context}>
      <Check result={run.assessment.checks[0]} run={run} job={run.jobs[0]} />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText('Provisional')).toBeTruthy()
  expect(screen.getByText('Inferred expectation')).toBeTruthy()
  expect(screen.getByText('stdout equals ok')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Step logs' }))
  await screen.findByText('No log entries recorded yet.')
  expect(context.api.logs).toHaveBeenCalledWith(
    run.id,
    { job_id: 'job', attempt_id: 'attempt', after: 0, limit: 200 },
    expect.any(AbortSignal),
  )
  expect((screen.getByLabelText('Step') as HTMLSelectElement).value).toBe('invoke')
})

it('does not embed active documents or offer corrupt downloads', async () => {
  const run = sample()
  const context = workspace(run)
  const artifact = vi.fn().mockResolvedValue(new Blob(['short']))
  context.api.artifact = artifact
  const observation = run.jobs[0].trials[0].attempts[0].observations[0]
  observation.files.push({
    id: 'file',
    name: 'output.html',
    media_type: 'text/html',
    bytes: 88,
    digest: 'digest',
  })
  render(
    <WorkspaceContext.Provider value={context}>
      <Evidence observation={observation} runId={run.id} />
    </WorkspaceContext.Provider>,
  )
  expect(screen.queryByRole('button', { name: 'View image' })).toBeNull()
  expect(artifact).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole('button', { name: 'Download' }))
  await screen.findByText(/size differs/)
  expect(artifact).toHaveBeenCalledWith(run.id, 'file', expect.any(AbortSignal))
  vi.stubGlobal('crypto', webcrypto)
  artifact.mockResolvedValue(new NodeBlob(['x'.repeat(88)]))
  fireEvent.click(screen.getByRole('button', { name: 'Download' }))
  await screen.findByText(/digest differs/)
})

it('distinguishes empty observations from absent evidence and pending checks', () => {
  const run = sample()
  const check = run.assessment.checks[0]
  check.actual = ''
  const { rerender } = render(<Check result={check} run={run} />)
  expect(screen.getByText('""')).toBeTruthy()
  run.plan.definition.behaviors[0].check.comparison = 'exists'
  rerender(<Check result={check} run={run} />)
  expect(screen.getByText('(absent)')).toBeTruthy()
  rerender(<Check result={{ ...check, verdict: 'running' }} run={run} />)
  expect(screen.getByText('—')).toBeTruthy()
  rerender(<Check result={{ ...check, verdict: 'pass', actual: '\t' }} run={run} />)
  expect(screen.getByText('"\\t"')).toBeTruthy()
})

it.each(['run_id', 'job_id', 'attempt_id'])(
  'discards log pages with a mismatched %s',
  async (field) => {
    const run = sample()
    const context = workspace(run)
    context.api.logs = vi.fn().mockResolvedValue({
      entries: [
        {
          sequence: 1,
          run_id: run.id,
          job_id: run.jobs[0].id,
          attempt_id: 'attempt',
          [field]: 'different',
          message: 'Another scope',
        },
      ],
      next: 1,
      more: false,
    })
    render(
      <WorkspaceContext.Provider value={context}>
        <RunLogs run={run} job={run.jobs[0]} attemptId="attempt" />
      </WorkspaceContext.Provider>,
    )
    await screen.findByText(/Log entries did not match/)
    expect(screen.queryByText('Another scope')).toBeNull()
  },
)
