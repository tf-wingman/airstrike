import { afterEach, expect, it, vi } from 'vitest'
import { Api } from './api'

const id = '0194403d-3000-729d-8bc8-943947110798'
const origin = 'https://tests.example'
const api = new Api(origin, 'fixture')
const prefix = origin + '/api/v1/targets/' + id

afterEach(() => vi.unstubAllGlobals())

it('reads pinned matrix pages and keys only the actual cell edit for replay', async () => {
  const fetch = vi.fn().mockImplementation(() => Response.json({}))
  vi.stubGlobal('fetch', fetch)
  const target = api.target(id)
  const query = { revision: 9, matrix: 'editing', offset: 64, limit: 32, when: {}, columns: [] }
  fetch.mockRejectedValueOnce(new Error('offline'))
  await expect(target.matrixPage(query)).rejects.toThrow()
  await target.matrixPage(query)
  const data = {
    revision: 9,
    reason: 'Enable',
    edits: [
      {
        matrix: 'editing',
        column: 'action:open',
        config: { os: 'Linux' },
        from: null,
        intent: 'required' as const,
        reset_expected: false,
      },
    ],
  }
  fetch.mockRejectedValueOnce(new Error('offline'))
  await expect(target.saveMatrixCells(data)).rejects.toThrow()
  await target.saveMatrixCells(data)
  const [attempt, read, first, write] = fetch.mock.calls
  expect(read[0]).toBe(prefix + '/matrix/page')
  expect(read[1].body).toBe(JSON.stringify(query))
  expect(read[1].headers.get('Idempotency-Key')).not.toBe(attempt[1].headers.get('Idempotency-Key'))
  expect(write[0]).toBe(prefix + '/matrix/cells')
  expect(write[1].body).toBe(JSON.stringify(data))
  expect(write[1].headers.get('Idempotency-Key')).toBeTruthy()
  expect(write[1].headers.get('Idempotency-Key')).toBe(first[1].headers.get('Idempotency-Key'))
})

it('reads and records human references against the exact Target, run, check and attempt', async () => {
  const fetch = vi.fn().mockImplementation(() => Response.json({}))
  vi.stubGlobal('fetch', fetch)
  const target = api.target(id)
  const input = {
    assessment_digest: 'frozen',
    key: 'test&x',
    trial_id: 'trial',
    attempt_id: 'attempt',
    verdict: 'inconclusive' as const,
    reason: 'Two readings are equally plausible.',
    previous_id: 'previous',
  }
  await target.calibration('one')
  await target.referenceHistory('one', input.key, input.trial_id)
  await target.recordReference('one', input)
  const [stats, history, write] = fetch.mock.calls
  expect(stats[0]).toBe(prefix + '/runs/one/calibration')
  expect(history[0]).toBe(stats[0] + '/history?key=test%26x&trial_id=trial')
  expect(write[0]).toBe(stats[0])
  expect(write[1]).toMatchObject({ method: 'POST', body: JSON.stringify(input) })
  expect(write[1].headers.get('Idempotency-Key')).toBeTruthy()
})

it('limits run history by cursor and can read one summary independently', async () => {
  const fetch = vi.fn().mockImplementation(() => Response.json([]))
  vi.stubGlobal('fetch', fetch)
  const target = api.target(id)
  await target.runs({ limit: 50, before: 'abc&limit=100' })
  await target.runSummary('abc')
  await target.events({ tail: true })
  await target.openRuns()
  expect(fetch.mock.calls[0][0]).toBe(prefix + '/runs?limit=50&before=abc%26limit%3D100')
  expect(fetch.mock.calls[1][0]).toBe(prefix + '/runs/abc/summary')
  expect(fetch.mock.calls[2][0]).toBe(prefix + '/events?tail=true')
  expect(fetch.mock.calls[3][0]).toBe(prefix + '/runs?open=true')
  expect(() => target.runSummary('../outside')).toThrow('identifier')
})

it('keeps command, report and log requests under the active Target', async () => {
  const fetch = vi.fn().mockImplementation(() => Response.json({ ok: true }))
  vi.stubGlobal('fetch', fetch)
  const target = api.target(id)
  const control = { command: 'stop' as const, job_id: null, revision: 4 }
  await target.control('run', control)
  await target.logs('run', { after: 0, job_id: 'x&after=2', attempt_id: undefined })
  expect(await target.report('run', 'json')).toBe('{"ok":true}')
  const [command, logs, report] = fetch.mock.calls
  expect(command[0]).toBe(prefix + '/runs/run/control')
  expect(command[1]).toMatchObject({ method: 'POST', body: JSON.stringify(control) })
  expect(logs[0]).toBe(prefix + '/runs/run/logs?after=0&job_id=x%26after%3D2')
  expect(report[0]).toBe(prefix + '/runs/run/report?format=json')
})

it('rejects untrusted deep links with path components', () => {
  const target = api.target(id)
  expect(() => api.target('..')).toThrow('Target')
  for (const value of ['..', '../x', '%2e%2e', 'agent#token', '/x', 'x?y']) {
    expect(() => target.run(value)).toThrow('identifier')
    expect(() => target.interrupt(value)).toThrow('identifier')
  }
})

it('aborts pending Target requests and prevents later calls using its stale API', async () => {
  const fetch = vi.fn().mockImplementation(
    (_, init) =>
      new Promise((_, reject) => {
        init.signal.addEventListener('abort', () => reject(init.signal.reason))
      }),
  )
  vi.stubGlobal('fetch', fetch)
  const abort = new AbortController()
  const target = api.target(id, abort.signal)
  const load = target.detail(new AbortController().signal)
  abort.abort()
  await expect(load).rejects.toThrow()
  await expect(target.messages('coordinator')).rejects.toThrow()
  expect(fetch).toHaveBeenCalledOnce()
})
