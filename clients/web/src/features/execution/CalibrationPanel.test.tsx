// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { ApiError } from '../../connection'
import { WorkspaceContext } from '../../workspace'
import { CalibrationPanel } from './CalibrationPanel'
import { calibration, judged, reference } from './tests/judge'
import { sample, workspace } from './tests/sample'

afterEach(cleanup)

function panel(run = judged(), stale = false) {
  const unsubscribe = vi.fn()
  const watchReferences = vi.fn((_id: string, _reload: () => void) => unsubscribe)
  const ctx = workspace(run, {
    watchReferences,
    me: { id: 'tester', name: 'Tester', admin: false },
  })
  const read = vi.fn().mockResolvedValue(calibration(run))
  ctx.api.calibration = read
  render(
    <WorkspaceContext.Provider value={ctx}>
      <CalibrationPanel run={run} stale={stale} />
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
  expect(screen.queryByLabelText('Expected behavior to review')).toBeNull()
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
  const rubric = run.plan.definition.behaviors[0].check.rubric
  expect(drawer.getAllByText(rubric, { exact: false })).toHaveLength(1)
  expect(drawer.queryByText('Expected')).toBeNull()
  expect(drawer.queryByText('Observed')).toBeNull()
  expect(
    drawer.getByText('Requests usually take one business day to process.').closest('details'),
  ).toBeNull()
  const reason = drawer.getByText('No acknowledgement.')
  expect(reason.closest('details')?.open).toBe(false)
  fireEvent.click(drawer.getByText('Judge decision and citations'))
  expect(reason.closest('details')?.open).toBe(true)
  expect(drawer.getByText('/stdout')).toBeTruthy()
  expect(drawer.getByText(run.assessment.digest).closest('details')?.open).toBe(false)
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

it.each([false, 0])(
  'keeps a structured response of %s visible even without stdout',
  async (value) => {
    const run = judged()
    const observation = run.jobs[0].trials[0].attempts[0].observations[0]
    observation.stdout = ' '
    observation.data = value
    panel(run)
    const drawer = await review()
    expect(drawer.getByText(String(value)).closest('details')).toBeNull()
    expect(drawer.queryByText('Observed reply')).toBeNull()
  },
)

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

async function review() {
  toggle()
  fireEvent.click(await screen.findByRole('button', { name: 'Review grade' }))
  return within(screen.getByRole('dialog'))
}

it.each(['viewer', 'archive'] as const)(
  'keeps %s review read-only while preserving evidence',
  async (mode) => {
    const { ctx } = panel()
    if (mode === 'viewer') ctx.target.access = 'viewer'
    else ctx.target.archived = true
    const drawer = await review()
    expect(drawer.getByText('Observation and evidence')).toBeTruthy()
    expect(drawer.queryByLabelText('Human decision')).toBeNull()
    expect(drawer.queryByRole('button', { name: 'Record reference' })).toBeNull()
  },
)

it('validates the required independent label, nonempty reason and exact UTF-8 limit', async () => {
  const run = judged()
  const { ctx, read } = panel(run)
  const reason = '😀'.repeat(256)
  const entry = { ...reference(run), reason }
  ctx.api.recordReference = vi.fn().mockResolvedValue(entry)
  const drawer = await review()
  const submit = drawer.getByRole('button', { name: 'Record reference' }) as HTMLButtonElement
  const write = (value: string) =>
    fireEvent.change(drawer.getByLabelText('Reason'), { target: { value } })
  write(reason)
  expect(submit.disabled).toBe(true)
  fireEvent.change(drawer.getByLabelText('Human decision'), { target: { value: 'pass' } })
  for (const invalid of ['', '  ', reason + 'x', 'a\0b']) {
    write(invalid)
    expect(submit.disabled).toBe(true)
  }
  write(reason)
  expect(submit.disabled).toBe(false)
  expect(ctx.api.recordReference).not.toHaveBeenCalled()
  read.mockResolvedValue(calibration(run, [entry]))
  fireEvent.click(submit)
  await screen.findByText('1 / 1 human passes')
  expect(ctx.api.recordReference).toHaveBeenCalledWith(
    run.id,
    {
      assessment_digest: run.assessment.digest,
      key: 'check',
      trial_id: 'trial',
      attempt_id: 'attempt',
      previous_id: null,
      verdict: 'pass',
      reason,
    },
    expect.any(AbortSignal),
  )
  expect(ctx.notice).toHaveBeenCalledWith(expect.stringContaining('unchanged'), 'success')
  expect(run.assessment.checks[0].verdict).toBe('fail')
  expect(run.assessment.checks[0].provisional).toBe(true)
})

it.each(['event', 'conflict'])(
  'preserves a correction until explicit review of a changed reference from %s',
  async (mode) => {
    const run = judged()
    const { ctx, read, watchReferences } = panel(run)
    ctx.target.access = 'owner'
    const previous = reference(run)
    const concurrent = { ...previous, id: 'second', reason: 'New review', previous_id: previous.id }
    const desired = {
      ...previous,
      id: 'third',
      reason: 'Needs more evidence',
      previous_id: concurrent.id,
      verdict: 'inconclusive' as const,
    }
    read.mockResolvedValue(calibration(run, [previous]))
    const save = vi.fn().mockResolvedValue(desired)
    ctx.api.recordReference = save
    const drawer = await review()
    const submit = drawer.getByRole('button', { name: 'Correct reference' }) as HTMLButtonElement
    fireEvent.change(drawer.getByLabelText('Human decision'), {
      target: { value: desired.verdict },
    })
    fireEvent.change(drawer.getByLabelText('Reason'), { target: { value: desired.reason } })
    read.mockResolvedValue(calibration(run, [concurrent]))
    if (mode === 'conflict') {
      save.mockRejectedValueOnce(new ApiError('Conflict', 'conflict', 409))
      fireEvent.click(submit)
      expect(save.mock.calls[0][1].previous_id).toBe(previous.id)
    } else act(() => watchReferences.mock.calls[0][1]())
    await drawer.findByText(concurrent.reason)
    expect(submit.disabled).toBe(true)
    fireEvent.click(drawer.getByRole('button', { name: 'Use latest reference' }))
    expect(submit.disabled).toBe(false)
    read.mockResolvedValue(calibration(run, [desired]))
    fireEvent.click(submit)
    await screen.findByText('Ambiguous human references 1')
    expect(save).toHaveBeenLastCalledWith(
      run.id,
      expect.objectContaining({
        previous_id: concurrent.id,
        verdict: desired.verdict,
        reason: desired.reason,
      }),
      expect.any(AbortSignal),
    )
  },
)

it('blocks writes while run data is stale', async () => {
  panel(judged(), true)
  const drawer = await review()
  fireEvent.change(drawer.getByLabelText('Human decision'), { target: { value: 'pass' } })
  fireEvent.change(drawer.getByLabelText('Reason'), { target: { value: 'Acknowledged' } })
  expect(
    (drawer.getByRole('button', { name: 'Record reference' }) as HTMLButtonElement).disabled,
  ).toBe(true)
  expect(drawer.getByText(/out of date/)).toBeTruthy()
})
