// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { ApiError } from '../../connection'
import { WorkspaceContext } from '../../workspace'
import { CalibrationPanel } from './CalibrationPanel'
import { calibration, judged, reference } from './tests/judge'
import { sample, workspace } from './tests/sample'

afterEach(cleanup)

function panel(run = judged()) {
  const unsubscribe = vi.fn()
  const watchReferences = vi.fn((_id: string, _reload: () => void) => unsubscribe)
  const ctx = workspace(run, { watchReferences })
  const read = vi.fn().mockResolvedValue(calibration(run))
  ctx.api.calibration = read
  render(
    <WorkspaceContext.Provider value={ctx}>
      <CalibrationPanel run={run} stale={false} />
    </WorkspaceContext.Provider>,
  )
  return { read, watchReferences, unsubscribe, ctx }
}

function toggle() {
  fireEvent.click(screen.getByRole('button', { name: /Judge calibration/ }))
}

it.each([sample(), { ...judged(), status: 'running' as const }])(
  'omits calibration for deterministic and unfinished runs',
  (run) => {
    const { read, watchReferences } = panel(run)
    expect(screen.queryByText('Judge calibration')).toBeNull()
    expect(read).not.toHaveBeenCalled()
    expect(watchReferences).not.toHaveBeenCalled()
  },
)

it('reads only while open, distinguishes abstention and uncertainty, and updates on events', async () => {
  const run = judged()
  const { read, watchReferences, unsubscribe } = panel(run)
  expect(read).not.toHaveBeenCalled()
  expect(watchReferences).not.toHaveBeenCalled()
  toggle()
  await screen.findByText('Unreviewed')
  expect(read).toHaveBeenCalledOnce()
  const reviewed = calibration(run, [reference(run)])
  read.mockResolvedValue(reviewed)
  expect(watchReferences.mock.calls[0][0]).toBe(run.id)
  act(() => watchReferences.mock.calls[0][1]())
  await screen.findByText('1 / 1 human passes')
  const ratio = (title: string) => within(screen.getByText(title).parentElement!)
  expect(ratio('False rejects').getByText('100%')).toBeTruthy()
  expect(ratio('False accepts').getByText('Unavailable')).toBeTruthy()
  expect(ratio('Judge abstentions').getByText('0 / 1 eligible grades')).toBeTruthy()
  expect(screen.getByText('Abstentions with a decisive human reference 0')).toBeTruthy()
  const ambiguous = calibration(run, [{ ...reference(run), verdict: 'inconclusive' }])
  read.mockResolvedValue(ambiguous)
  fireEvent.click(screen.getByRole('button', { name: 'Refresh calibration' }))
  await screen.findByText('Ambiguous human references 1')
  expect(ratio('False rejects').getByText('Unavailable')).toBeTruthy()
  expect(ratio('Reviewed').getByText('1 / 1 eligible grades')).toBeTruthy()
  toggle()
  expect(unsubscribe).toHaveBeenCalledOnce()
})

it('rejects unrelated evidence, supports retry and clears cached grades on revoked access', async () => {
  const run = judged()
  const { read } = panel(run)
  read.mockResolvedValueOnce({ ...calibration(run), assessment_digest: 'different' })
  toggle()
  await screen.findByText(/Calibration does not match/)
  expect(screen.queryByLabelText('Behavior to review')).toBeNull()
  const refresh = screen.getByRole('button', { name: 'Refresh calibration' })
  fireEvent.click(refresh)
  await screen.findByText('Unreviewed')
  read.mockRejectedValueOnce(new ApiError('Access revoked', 'denied', 403))
  fireEvent.click(refresh)
  await screen.findByText('Access revoked')
  expect(screen.queryByText('Unreviewed')).toBeNull()
})

it('compares the frozen rubric, evidence and human decision, fetching trial history only on demand', async () => {
  const run = judged()
  const { ctx, read } = panel(run)
  const earlier = reference(run)
  const current = { ...earlier, id: 'second', previous_id: earlier.id, reason: 'Second opinion' }
  read.mockResolvedValue(calibration(run, [current]))
  ctx.api.referenceHistory = vi.fn().mockResolvedValue([current, earlier])
  toggle()
  fireEvent.click(await screen.findByRole('button', { name: 'Review grade' }))
  const drawer = within(screen.getByRole('dialog'))
  expect(drawer.getByText('Second opinion')).toBeTruthy()
  expect(drawer.getByText('The reply must acknowledge the request.')).toBeTruthy()
  fireEvent.click(drawer.getByText('Observation and evidence'))
  expect(drawer.getByText('Exit 0')).toBeTruthy()
  expect(ctx.api.logs).not.toHaveBeenCalled()
  expect(ctx.api.referenceHistory).not.toHaveBeenCalled()
  fireEvent.click(drawer.getByRole('button', { name: 'Show history' }))
  await drawer.findByText(earlier.reason)
  expect(ctx.api.referenceHistory).toHaveBeenCalledWith(
    run.id,
    'check',
    'trial',
    expect.any(AbortSignal),
  )
  fireEvent.click(drawer.getByRole('button', { name: 'Hide history' }))
  expect(drawer.queryByText(earlier.reason)).toBeNull()
})

it('rejects a history entry from a superseded attempt', async () => {
  const run = judged()
  const { ctx } = panel(run)
  ctx.api.referenceHistory = vi.fn().mockResolvedValue([{ ...reference(run), attempt_id: 'other' }])
  toggle()
  fireEvent.click(await screen.findByRole('button', { name: 'Review grade' }))
  fireEvent.click(screen.getByRole('button', { name: 'Show history' }))
  await screen.findByText(/does not match this assessment and attempt/)
  expect(screen.queryByText(reference(run).reason)).toBeNull()
})
