// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { ReportTools } from './reports'
import { sample, workspace } from './tests/sample'

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('allows a viewer to verify a report without launching a run or invoking chat', async () => {
  const run = sample()
  const ctx = workspace(run, { canWrite: false })
  ctx.api.replay = vi.fn().mockResolvedValue(run.assessment)
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ReportTools run={run} stale={false} />
    </WorkspaceContext.Provider>,
  )
  expect(ctx.api.replay).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole('button', { name: 'Replay' }))
  await screen.findByText('Replay matches the displayed assessment.')
  expect(ctx.api.replay).toHaveBeenCalledWith(run.id, expect.any(AbortSignal))
  expect(ctx.launch).not.toHaveBeenCalled()
  expect(ctx.ask).not.toHaveBeenCalled()
})

it('saves the requested format without inserting the HTML into the workspace', async () => {
  const run = sample()
  const ctx = workspace(run)
  ctx.api.report = vi.fn().mockResolvedValue('<script>test()</script>')
  const createObjectURL = vi.fn().mockReturnValue('blob:report')
  vi.stubGlobal(
    'URL',
    class extends URL {
      static createObjectURL = createObjectURL
    },
  )
  const clicked = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ReportTools run={run} stale={false} />
    </WorkspaceContext.Provider>,
  )
  fireEvent.click(screen.getByRole('button', { name: 'Export' }))
  fireEvent.change(screen.getByLabelText('File format'), { target: { value: 'html' } })
  fireEvent.click(screen.getByRole('button', { name: 'Download report' }))
  await waitFor(() => expect(clicked).toHaveBeenCalledOnce())
  expect(ctx.api.report).toHaveBeenCalledWith(run.id, 'html', expect.any(AbortSignal))
  expect(createObjectURL.mock.calls[0][0].type).toBe('text/html;charset=utf-8')
  expect(document.querySelector('script')).toBeNull()
})

it('does not assign a product verdict to replayed empty selections', async () => {
  const run = sample()
  run.assessment.coverage.selected = 0
  run.assessment.counts.fail = 0
  run.assessment.verdict = 'not_run'
  const ctx = workspace(run)
  ctx.api.replay = vi.fn().mockResolvedValue(run.assessment)
  render(
    <WorkspaceContext.Provider value={ctx}>
      <ReportTools run={run} stale={false} />
    </WorkspaceContext.Provider>,
  )
  fireEvent.click(screen.getByRole('button', { name: 'Replay' }))
  await screen.findByText('No selection')
  expect(screen.queryByText('Not run')).toBeNull()
})
