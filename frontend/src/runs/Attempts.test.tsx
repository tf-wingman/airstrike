// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { Attempts } from './Attempts'
import type { Attempt, VariantResult } from './results'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

function attempt(overrides: Partial<Attempt> = {}): Attempt {
  return {
    attempt: 1, native_attempt: 1, started: true, outcome: 'failed', native_outcome: 'failed',
    reason: 'Wrong name', cleanup: 'incomplete', trials: 0, duration_ms: 0, evidence: ['action.txt'],
    checks: [{
      step_id: 'read', check_id: 'name', required: true, cleanup: false, expected: null, actual: 'X',
      comparison: 'eq', outcome: 'failed', reason: '', manual_by: '', manual: null,
    }],
    ...overrides,
  }
}

const result: VariantResult = {
  case_id: 'rename', revision: 3, variant_id: 'viewer', target: 'test-2', profile_id: 'api',
  native_id: 'read_back', outcome: 'failed', reason: '', attempts: [attempt()],
}

it('retains the first failure and incomplete cleanup when the runner passes on retry without check evidence', () => {
  const retry = attempt({ attempt: 2, outcome: 'unverified', native_outcome: 'passed',
    checks: [], evidence: [], reason: '', cleanup: null })
  render(<Attempts result={{ ...result, attempts: [attempt(), retry] }} evidenceUrl={path => '/files/' + path} />)
  for (const label of ['First failure', 'Incomplete', 'Attempt 2', 'Unverified', 'No individual check evidence.', 'null']) {
    expect(screen.getByText(label)).toBeTruthy()
  }
  expect(screen.getByRole('link').getAttribute('href')).toBe('/files/action.txt')
  expect(screen.getByText('null').className).toBe('syntax-constant')
  expect(screen.getByText('"X"').className).toBe('syntax-string')
})

it('opens just the linked JSONL rows on demand, keeping repeated observations and exact text', async () => {
  const user = userEvent.setup()
  const path = 'invocation-19/events.jsonl'
  const check = { ...attempt().checks[0], event_lines: [2, 4], actual: undefined, reason: 'Ambiguous repeated observation' }
  const retry = attempt({ attempt: 3, evidence: ['invocation-19/process.json', path], checks: [check] })
  const first = '{"native_id":"read_back","step_id":"read","check_id":"name","actual":"<b>X</b>","outcome":"passed"}'
  const second = first.replace('"<b>X</b>"', '9007199254740993')
  const fetch = vi.fn(async () => new Response(['', first, 'another check', second].join('\r\n')))
  vi.stubGlobal('fetch', fetch)
  render(<Attempts result={{ ...result, attempts: [attempt(), retry] }} evidenceUrl={file => '/files/' + file} />)
  expect(fetch).not.toHaveBeenCalled()
  expect(screen.getByRole('link', { name: path }).hasAttribute('download')).toBe(true)
  const button = screen.getByRole('button', { name: /View evidence .*2 lines.*name, attempt 3/ })
  button.focus()
  await user.keyboard('{Enter}')
  const evidence = await screen.findByLabelText('Evidence for name')
  expect(fetch).toHaveBeenCalledWith('/files/' + path, expect.objectContaining({ redirect: 'error' }))
  expect([...evidence.querySelectorAll('pre')].map(node => node.textContent)).toEqual([first, second])
  expect(evidence.querySelector('b')).toBeNull()
  expect(screen.getByText('Line 2')).toBeTruthy()
  expect(screen.getByText('Line 4')).toBeTruthy()
  await user.keyboard('{Enter}')
  expect(document.activeElement).toBe(button)
  expect(screen.queryByLabelText('Evidence for name')).toBeNull()
})

it('does not guess a source file or line for old, missing or ambiguous evidence', () => {
  const file = 'invocation-4/events.jsonl'
  const checks = [{ ...attempt().checks[0], event_lines: [1] }]
  const attempts = [
    attempt({ evidence: [file] }),
    attempt({ attempt: 2, checks, evidence: ['notes/events.jsonl'] }),
    attempt({ attempt: 3, checks, evidence: [file, 'invocation-2/events.jsonl'] }),
    attempt({ attempt: 4, checks, evidence: [file] }),
    attempt({ attempt: 5, checks: [{ ...checks[0], event_lines: [0] }], evidence: ['invocation-5/events.jsonl'] }),
  ]
  render(<Attempts result={{ ...result, attempts }} evidenceUrl={path => path === file ? undefined : path} />)
  expect(screen.queryByRole('button', { name: /View evidence/ })).toBeNull()
  expect(screen.getAllByText('No event line linked to this check.')).toHaveLength(2)
  expect(screen.getAllByText('Event file unavailable for this check.')).toHaveLength(3)
})

it('cancels an open request when the linked file changes', async () => {
  const user = userEvent.setup()
  const check = { ...attempt().checks[0], event_lines: [1] }
  const saved = attempt({ native_attempt: 2, checks: [check], evidence: ['invocation-7/events.jsonl'] })
  const event = { native_id: 'read_back', step_id: 'read', check_id: 'name', attempt: 2, actual: 'new', outcome: 'passed' }
  const fetch = vi.fn().mockImplementationOnce(() => new Promise(() => {})).mockResolvedValueOnce(Response.json(event))
  vi.stubGlobal('fetch', fetch)
  const row = { ...result, attempts: [saved] }
  const { rerender } = render(<Attempts result={row} evidenceUrl={path => '/first/' + path} />)
  await user.click(screen.getByRole('button', { name: /View evidence .*line 1/ }))
  expect(screen.getByText('Loading evidence…')).toBeTruthy()
  rerender(<Attempts result={row} evidenceUrl={path => '/second/' + path} />)
  expect(fetch.mock.calls[0][1].signal.aborted).toBe(true)
  expect(await screen.findByText(JSON.stringify(event))).toBeTruthy()
})

it('reports a failed fetch and rejects malformed, missing and unrelated rows when reopened', async () => {
  const user = userEvent.setup()
  const check = { ...attempt().checks[0], event_lines: [1, 2, 3, 4] }
  const saved = attempt({ native_attempt: 2, checks: [check], evidence: ['invocation-7/events.jsonl'] })
  const event = { native_id: 'read_back', step_id: 'read', check_id: 'name', actual: 'other event' }
  const text = [JSON.stringify(event), 'invalid', JSON.stringify({ ...event, check_id: 'owner', attempt: 2 })].join('\n')
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(new Response('', { status: 404 }))
    .mockResolvedValueOnce(new Response(text)))
  render(<Attempts result={{ ...result, attempts: [saved] }} evidenceUrl={String} />)
  const button = screen.getByRole('button', { name: /View evidence/ })
  await user.click(button)
  expect(await screen.findByRole('alert')).toBeTruthy()
  await user.click(button)
  await user.click(button)
  expect(await screen.findAllByText(/unavailable for this check/)).toHaveLength(4)
  expect(screen.queryByText(/other event/)).toBeNull()
})

it('keeps missing actual distinct from null and records a manual judgment on the exact check', async () => {
  const user = userEvent.setup()
  const manual = { ...attempt().checks[0], actual: undefined, manual_by: 'Operator', comparison: 'judgment' }
  const observe = vi.fn().mockResolvedValue(undefined)
  const pending = attempt({ native_outcome: null, started: false, outcome: 'unverified', checks: [manual] })
  render(<Attempts result={{ ...result, native_id: '', attempts: [pending] }} evidenceUrl={String} observe={observe} />)
  expect(screen.getByText('Manual check due')).toBeTruthy()
  expect(screen.queryByText('Did not start')).toBeNull()
  expect(screen.getByText('No observation')).toBeTruthy()
  await user.click(screen.getByText(/Record manual check/))
  await user.type(screen.getByLabelText('Action performed'), 'Reload')
  await user.type(screen.getByLabelText('Actual observation'), 'null')
  await user.type(screen.getByLabelText('Evidence or reference'), 'Station log')
  await user.click(screen.getByRole('button', { name: 'Save observation' }))
  expect(observe).not.toHaveBeenCalled()
  await user.selectOptions(screen.getByLabelText(/Does the observation/), 'no')
  await user.click(screen.getByRole('button', { name: 'Save observation' }))
  expect(observe).toHaveBeenCalledWith({
    case_id: 'rename', revision: 3, variant_id: 'viewer', target: 'test-2', attempt: 1, check_id: 'name',
    actual: null, evidence: 'Station log', action: 'Reload', judgment: false,
  })
})

it('leaves the start unknown when a native attempt has no verdict or start evidence', () => {
  const unknown = attempt({ started: false, native_attempt: 0, native_outcome: null, outcome: 'unverified' })
  render(<Attempts result={{ ...result, attempts: [unknown] }} evidenceUrl={String} />)
  expect(screen.getByText('Start unknown')).toBeTruthy()
  expect(screen.queryByText('Did not start')).toBeNull()
  expect(screen.queryByText('Manual check due')).toBeNull()
})

it.each(['blocked', 'skipped'] as const)('shows a confirmed %s native attempt as unstarted', outcome => {
  const unstarted = attempt({ started: false, native_outcome: outcome, outcome })
  render(<Attempts result={{ ...result, attempts: [unstarted] }} evidenceUrl={String} />)
  expect(screen.getByText('Did not start')).toBeTruthy()
  expect(screen.queryByText('Start unknown')).toBeNull()
  expect(screen.queryByText('Manual check due')).toBeNull()
  expect(screen.queryByText(/Manual evidence applies/)).toBeNull()
})

it('explains why recording a manual check leaves an unstarted native test outstanding', () => {
  const checks = [{ ...attempt().checks[0], manual_by: 'Operator', actual: undefined }]
  const blocked = attempt({ started: false, native_outcome: 'blocked', outcome: 'blocked', checks })
  render(<Attempts result={{ ...result, attempts: [blocked] }} evidenceUrl={String} observe={vi.fn()} />)
  expect(screen.getByText('Did not start')).toBeTruthy()
  expect(screen.getByText(/cannot mark this native attempt as passed/)).toBeTruthy()
  expect(screen.getByText(/Record manual check/)).toBeTruthy()
})

it('rejects an unsafe JSON observation and preserves its original digits when the operator chooses text', async () => {
  const user = userEvent.setup()
  const manual = { ...attempt().checks[0], actual: undefined, manual_by: 'Operator' }
  const observe = vi.fn().mockResolvedValue(undefined)
  render(<Attempts result={{ ...result, attempts: [attempt({ checks: [manual] })] }} evidenceUrl={String} observe={observe} />)
  await user.click(screen.getByText(/Record manual check/))
  await user.type(screen.getByLabelText('Action performed'), 'Read serial')
  await user.type(screen.getByLabelText('Actual observation'), '9007199254740993')
  await user.type(screen.getByLabelText('Evidence or reference'), 'Station log')
  await user.click(screen.getByRole('button', { name: 'Save observation' }))
  expect(screen.getByRole('alert').textContent).toContain('outside the safe range')
  expect(observe).not.toHaveBeenCalled()
  await user.selectOptions(screen.getByLabelText('Value type'), 'text')
  await user.click(screen.getByRole('button', { name: 'Save observation' }))
  expect(observe).toHaveBeenCalledWith(expect.objectContaining({ actual: '9007199254740993' }))
})

it('requires a judgment and a valid value for every edited check before saving together', async () => {
  const user = userEvent.setup()
  const manual = { ...attempt().checks[0], actual: undefined, manual_by: 'Operator' }
  const checks = [manual, { ...manual, check_id: 'style', comparison: 'judgment', expected: 'Blue' }]
  const observe = vi.fn().mockResolvedValue(undefined)
  render(<Attempts result={{ ...result, attempts: [attempt({ checks })] }} evidenceUrl={String} observe={observe} />)
  const labels = screen.getAllByText(/Record manual check/)
  for (const label of labels) await user.click(label)
  for (const [index, value] of ['null', 'Green'].entries()) {
    await user.type(screen.getAllByLabelText('Action performed')[index], 'Inspect')
    await user.type(screen.getAllByLabelText('Actual observation')[index], value)
    await user.type(screen.getAllByLabelText('Evidence or reference')[index], 'Sheet')
  }
  const together = screen.getByRole('button', { name: 'Save 2 observations together' })
  await user.click(labels[1])
  await user.click(together)
  expect(labels[1].closest('details')?.open).toBe(true)
  expect(screen.getByRole('alert').textContent).toContain('Complete this observation')
  expect(observe).not.toHaveBeenCalled()
  await user.selectOptions(screen.getByLabelText(/Does the observation/), 'no')
  await user.type(screen.getByDisplayValue('null'), 'x')
  await user.click(together)
  expect(screen.getByRole('alert').textContent).toContain('Enter a JSON value')
  expect(observe).not.toHaveBeenCalled()
  await user.selectOptions(screen.getAllByLabelText('Value type')[0], 'text')
  await user.click(together)
  expect(observe).toHaveBeenCalledWith([
    expect.objectContaining({ check_id: 'name', actual: 'nullx', judgment: null }),
    expect.objectContaining({ check_id: 'style', actual: 'Green', judgment: false }),
  ])
})
