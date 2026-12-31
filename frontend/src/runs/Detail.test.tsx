// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { Runs } from './index'
import { duration } from '../duration'
import { page } from './testPage'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const run = {
  id: 'r1', generation: 7, status: 'running', trigger: 'Operator', files: [],
  created_at: '2026-12-31T17:00:00Z', test_revision: 'frozen',
  selection: { purpose: 'merge', targets: ['host'], selected: [{ case_id: 'read', variant_id: 'viewer' }] },
  progress: { total: 3, completed: 1, blocked: 1, active: ['host / read'], cleanup: ['Busy port'] },
}

it('keeps millisecond precision in short attempts and long parallel runs', () => {
  expect([0, 1, 999, 1000, 25_646, 124_668, 3_600_001, 90_000_000].map(duration)).toEqual([
    '0 ms', '1 ms', '999 ms', '1 s', '25.646 s', '2 min 4.668 s', '1 h 0 min 0.001 s', '25 h 0 min 0 s',
  ])
})

it('reviews saved evidence on request and drops stale answers without rewriting original counts', async () => {
  const user = userEvent.setup()
  let reviews = 0
  const counts = { selected: 2, attempts: 2, trials: 0, required_gaps: 2, required_obligations: 2 }
  const saved = { ...run, status: 'completed', source_revision: 'source', counts,
    result: { results: [], elapsed_ms: 55, runner_ms: 21, issues: [], unknown: [] } }
  vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
    expect(init.method).toBe('GET')
    if (!url.endsWith('/review?generation=7')) return Response.json(saved)
    reviews++
    if (reviews === 2) return Response.json({ error: 'The target build changed.' }, { status: 409 })
    return Response.json({ ...saved, generation: reviews === 1 ? 7 : 8,
      counts: { ...counts, required_gaps: 1 }, unavailable_count: 1,
      obligations: { 'refusal': [], 'fresh-read': ['Missing process record'] } })
  }))
  render(<Runs {...page({ run: 'r1' })} />)
  const review = await screen.findByRole('button', { name: 'Review release evidence' })
  expect(reviews).toBe(0)
  await user.click(review)
  expect(await screen.findByText('At review · Required evidence gaps · 1 of 2')).toBeTruthy()
  expect(screen.getByText('fresh-read · Missing process record')).toBeTruthy()
  expect(screen.getByText('1 unavailable evidence file')).toBeTruthy()
  expect(screen.queryByText(/refusal/)).toBeNull()
  await user.click(review)
  expect(await screen.findByText('The target build changed.')).toBeTruthy()
  expect(screen.queryByText(/At review/)).toBeNull()
  await user.click(review)
  expect(await screen.findByText('The review refers to another run revision.')).toBeTruthy()
  expect(screen.getByText('Saved report · Required evidence gaps · 2 of 2')).toBeTruthy()
})

it('finds assignments by frozen title while retaining their distinct IDs and variants', async () => {
  const user = userEvent.setup()
  const selected = ['case-a', 'case-b', 'case-c'].map(case_id => ({ case_id, variant_id: 'viewer' }))
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({
    ...run, status: 'completed', selection: { ...run.selection, selected },
    case_titles: { 'case-a': 'Open a draft', 'case-b': 'Open a draft' },
    result: {
      issues: [], unknown: [], elapsed_ms: 5, runner_ms: 4,
      results: selected.map(item => ({ ...item, target: 'host', outcome: 'blocked', attempts: [] })),
    },
  })))
  render(<Runs {...page({ run: 'r1' })} />)
  const field = await screen.findByLabelText('Search results')
  await user.type(field, 'OPEN')
  expect(screen.getByText('Assignments · 2 of 3')).toBeTruthy()
  expect(screen.getByRole('button', { name: /Open a draft.*case-a \/ viewer/ })).toBeTruthy()
  expect(screen.getByRole('button', { name: /Open a draft.*case-b \/ viewer/ })).toBeTruthy()
  await user.clear(field)
  await user.type(field, 'case-c')
  expect(screen.getByRole('button', { name: /case-c \/ viewer/ })).toBeTruthy()
})

it('opens a linked attempt on a late page, pages by target and filters over the entire run', async () => {
  const selected = Array.from({ length: 500 }, (_, i) => ({ case_id: 'case-' + i, variant_id: 'read' }))
  const targets = ['one', 'two']
  const props = page({ run: 'r1', case_id: 'case-499', variant: 'read', target: 'two', attempt: '1' })
  vi.stubGlobal('fetch', vi.fn(async (path: string) => Response.json(path.includes('/resolve?') ? {} : {
    ...run, status: 'completed', selection: { ...run.selection, selected, targets },
    result: {
      issues: [], unknown: [], elapsed_ms: 5, runner_ms: 4,
      results: selected.flatMap(item => targets.map(target => ({
        ...item, target, revision: 1, outcome: 'blocked',
        attempts: [{ attempt: 1, started: false, outcome: 'blocked', checks: [], evidence: [] }],
      }))),
    },
  })))
  const user = userEvent.setup()
  const { rerender } = render(<Runs {...props} />)
  expect(await screen.findByText('991–1000 of 1000')).toBeTruthy()
  expect(document.activeElement).toBe(screen.getByRole('region', { name: 'Attempt 1' }))
  expect(screen.getByRole('button', { expanded: true }).textContent).toContain('two')
  await user.click(screen.getByRole('button', { name: 'Previous assignments' }))
  expect(props.navigate).toHaveBeenCalledWith('runs', { run: 'r1' })
  rerender(<Runs {...props} params={{ run: 'r1' }} />)
  expect(screen.getByText('961–990 of 1000')).toBeTruthy()
  expect(screen.getAllByRole('button', { expanded: false })).toHaveLength(30)
  await user.selectOptions(screen.getByLabelText('Target'), 'one')
  expect(screen.getByText('1–30 of 500')).toBeTruthy()
  await user.type(screen.getByLabelText('Search results'), 'case-451')
  expect(screen.getByText('Assignments · 1 of 1000')).toBeTruthy()
  expect(screen.getByRole('button', { name: /case-451/ }).textContent).toContain('one')
})

it('shows parallel commands as a list and omits an empty event identity', async () => {
  const progress = { ...run.progress, active: ['host / read', 'host / save'],
    event: { source: 'host', sequence: 20, case_id: '', variant_id: '', event: 'Collect' } }
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ ...run, progress })))
  render(<Runs {...page({ run: run.id })} />)
  const heading = await screen.findByText('2 active commands')
  expect(heading.closest('details')?.open).toBe(false)
  await userEvent.setup().click(heading)
  expect(screen.getByText('host / save').tagName).toBe('LI')
  expect(screen.getByText('host #20 · Collect')).toBeTruthy()
})

it('pauses new assignments, resumes and confirms stop with the visible generation', async () => {
  const user = userEvent.setup()
  const actions: unknown[] = []
  let snapshot = { ...run, id: '019b6f40-32ba-7365-80db-21dfeb380f02' }
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/control')) {
      const body = JSON.parse(String(init.body))
      actions.push(body)
      snapshot = { ...snapshot, status: body.action === 'pause' ? 'paused' : 'running', generation: snapshot.generation + 1 }
    }
    return Response.json(snapshot)
  }))
  render(<Runs {...page({ run: snapshot.id })} />)
  expect(await screen.findByText('1 of 3 assignments · 1 blocked')).toBeTruthy()
  expect(screen.getByRole('heading', { name: 'Merge · eb380f02' }).title).toBe(snapshot.id)
  expect(screen.getByText('Cleanup · Busy port')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Pause' }))
  await user.click(await screen.findByRole('button', { name: 'Resume' }))
  await screen.findByRole('button', { name: 'Pause' })
  vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
  await user.click(screen.getByRole('button', { name: 'Stop' }))
  expect(actions).toHaveLength(2)
  await user.click(screen.getByRole('button', { name: 'Stop' }))
  expect(actions).toEqual([
    { action: 'pause', generation: 7 }, { action: 'resume', generation: 8 }, { action: 'stop', generation: 9 },
  ])
})

it('keeps the original failure visible after a passing retry without offering another retry', async () => {
  const attempts = ['failed', 'passed'].map((outcome, i) => ({
    attempt: i + 1, started: true, outcome, checks: [], evidence: [],
  }))
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({
    ...run, status: 'completed', retry_candidate: false,
    result: {
      issues: [], unknown: [], elapsed_ms: 4, runner_ms: 3,
      results: [{ case_id: 'read', variant_id: 'viewer', revision: 4, target: 'host', outcome: 'failed', attempts }],
    },
  })))
  render(<Runs {...page({ run: 'r1' })} />)
  expect(await screen.findByText(/2 attempts · First failure #1/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Retry eligible work' })).toBeNull()
})

it('opens the frozen case and a specific evidence path, retaining earlier attempts when retrying', async () => {
  const user = userEvent.setup()
  const props = page({ run: 'r1', case_id: 'read', variant: 'viewer', target: 'host' })
  const actions: unknown[] = []
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/control')) actions.push(JSON.parse(String(init.body)))
    return Response.json({
      ...run, status: 'completed', retry_candidate: true,
      result: {
        issues: [], unknown: ['unmapped-test'], elapsed_ms: 5, runner_ms: 4,
        results: [{
          case_id: 'read', variant_id: 'viewer', revision: 4, target: 'host', outcome: 'failed', reason: 'Bad name',
          attempts: [{ attempt: 1, started: true, outcome: 'failed', checks: [], evidence: ['logs/1#2.txt'] }],
        }],
      },
    })
  }))
  render(<Runs {...props} />)
  expect(await screen.findByText('First failure')).toBeTruthy()
  expect(screen.getByText('Unmatched results · unmapped-test')).toBeTruthy()
  expect(screen.getByRole('link', { name: /1#2/ }).getAttribute('href')).toBe('/api/projects/sample/runs/r1/file?path=logs%2F1%232.txt')
  await user.click(screen.getByRole('button', { name: 'Open case revision 4' }))
  expect(props.navigate).toHaveBeenCalledWith('suites', { case_id: 'read', revision: 'frozen', variant: 'viewer' })
  await user.click(screen.getByRole('button', { name: 'Retry eligible work' }))
  await waitFor(() => expect(actions).toEqual([{ action: 'retry', generation: 7 }]))
  expect(screen.getByText('First failure')).toBeTruthy()
})

it('opens the linked attempt, shows its frozen action and protects unsaved manual input', async () => {
  const user = userEvent.setup()
  const props = page({ run: 'r1', case_id: 'read', variant: 'viewer', target: 'host', attempt: '2' })
  const observation = vi.fn()
  let reads = 0
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (path.endsWith('/observe')) {
      observation(JSON.parse(String(init.body)))
      return Response.json({
        ...run, status: 'completed', generation: 8, parser_revision: 'updated',
        result: { issues: [], unknown: [], elapsed_ms: 5, runner_ms: 4, results: [] },
      })
    }
    if (path.includes('/resolve?')) {
      expect(path).toContain('case_id=read&variant=viewer&revision=frozen')
      return Response.json({
        case_id: 'read', revision: 4, variant: { id: 'viewer' },
        steps: [
          { id: 'save', actor: 'Owner', action: 'Save the document', control: 'pause', after: 'Request sent', timeout_ms: 200 },
          { id: 'refresh', actor: 'Owner', action: 'Read the document again', control: 'resume', after: 'Save completed',
            timeout_ms: 1500, checks: [{ id: 'name', observed: 'Stored name', manual_by: 'Operator' }] }
        ],
      })
    }
    reads++
    return Response.json({
      ...run, status: 'completed', unavailable: ['missing.txt'],
      result: {
        issues: [], unknown: [], elapsed_ms: 5, runner_ms: 4,
        results: [{
          case_id: 'read', variant_id: 'viewer', revision: 4, target: 'host', outcome: 'unverified',
          attempts: [{
            attempt: 2, started: true, outcome: 'unverified', evidence: ['missing.txt'],
            checks: [{ step_id: 'refresh', check_id: 'name', expected: 'D', outcome: 'unverified', manual_by: 'Operator', comparison: 'eq' }],
          }],
        }],
      },
    })
  }))
  render(<Runs {...props} />)
  expect(await screen.findByText('Read the document again')).toBeTruthy()
  expect(screen.getByText('Actor · Owner')).toBeTruthy()
  expect(screen.getByText('Control · resume')).toBeTruthy()
  expect(screen.getByText('Wait for · Save completed')).toBeTruthy()
  expect(screen.getByText('Timeout · 1500 ms')).toBeTruthy()
  expect(screen.queryByText(/Request sent/)).toBeNull()
  expect(document.activeElement).toBe(screen.getByRole('region', { name: 'Attempt 2' }))
  expect(screen.queryByRole('link', { name: 'missing.txt' })).toBeNull()
  await user.click(screen.getByText(/Record manual check/))
  await user.type(screen.getByLabelText('Action performed'), 'Read')
  const search = screen.getByRole<HTMLInputElement>('searchbox')
  expect(search.matches(':disabled')).toBe(true)
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({
    dirty: true, check_id: 'name', case_id: 'read', variant: 'viewer',
    filters: expect.objectContaining({ attempt: '2', assignment_case: 'read', assignment_target: 'host', target: '' }),
  }))
  await user.click(screen.getByRole('button', { name: 'Clear' }))
  expect(search.matches(':disabled')).toBe(false)
  await user.type(screen.getByLabelText('Action performed'), 'Read again')
  await user.type(screen.getByLabelText('Actual observation'), 'D')
  await user.type(screen.getByLabelText('Evidence or reference'), 'Change log')
  await user.click(screen.getByRole('button', { name: 'Save observation' }))
  expect(observation).toHaveBeenCalledWith({
    generation: 7, case_id: 'read', revision: 4, variant_id: 'viewer', target: 'host',
    attempt: 2, check_id: 'name', action: 'Read again', actual: 'D', evidence: 'Change log', judgment: null,
  })
  expect(await screen.findByText('updated')).toBeTruthy()
  expect(reads).toBe(1)
  expect(search.matches(':disabled')).toBe(false)
})

it('keeps the other manual draft open when saving a failure changes the filtered outcome', async () => {
  const user = userEvent.setup()
  const props = page({ run: 'r1' })
  const writes: { generation: number, check_id: string, actual: string }[] = []
  vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
    if (url.includes('/resolve?')) return Response.json({ revision: 1, steps: [] })
    if (url.endsWith('/observe')) {
      writes.push(JSON.parse(String(init.body)))
      return Response.json({})
    }
    const outcome = writes.length ? 'failed' : 'unverified'
    const checks = ['name', 'owner'].map((check_id, index) => ({
      step_id: 'read', check_id, comparison: 'eq', expected: 'D', manual_by: 'Operator',
      outcome: index < writes.length ? 'failed' : 'unverified',
      manual: index < writes.length ? { observer: 'Operator', time: run.created_at } : null,
    }))
    return Response.json({
      ...run, status: 'completed', generation: run.generation + writes.length,
      result: {
        issues: [], unknown: [], elapsed_ms: 5, runner_ms: 0,
        results: [{
          ...run.selection.selected[0], revision: 1, target: 'host', outcome,
          attempts: [{ attempt: 1, started: true, outcome, checks, evidence: [] }],
        }],
      },
    })
  }))
  const { rerender } = render(<Runs {...props} />)
  const filter = await screen.findByLabelText('Outcome')
  await user.selectOptions(filter, 'unverified')
  rerender(<Runs {...props} params={{ run: 'r1', case_id: 'read', variant: 'viewer', target: 'host' }} />)
  for (const button of screen.getAllByText(/Record manual check/)) await user.click(button)
  for (const [index, value] of ['X', 'Y'].entries()) {
    await user.type(screen.getAllByLabelText('Action performed')[index], 'Read')
    await user.type(screen.getAllByLabelText('Actual observation')[index], value)
    await user.type(screen.getAllByLabelText('Evidence or reference')[index], 'Log')
  }
  await user.click(screen.getAllByRole('button', { name: 'Save observation' })[0])
  expect(await screen.findByText('First failure')).toBeTruthy()
  expect(screen.getByDisplayValue('Y')).toBeTruthy()
  expect(filter.matches(':disabled')).toBe(true)
  await user.click(screen.getByRole('button', { name: 'Save observation' }))
  expect(await screen.findByText('No assignments match this selection.')).toBeTruthy()
  expect(filter.matches(':disabled')).toBe(false)
  expect(writes).toMatchObject([
    { generation: 7, check_id: 'name', actual: 'X' },
    { generation: 8, check_id: 'owner', actual: 'Y' },
  ])
})

it('saves only edited observations across attempts in one revision and keeps every draft after rejection', async () => {
  const user = userEvent.setup()
  const props = page({ run: 'r1', case_id: 'read', variant: 'viewer', target: 'host' })
  const observation = { case_id: 'read', variant_id: 'viewer', revision: 4, target: 'host', check_id: 'count' }
  const writes: unknown[] = []
  const attempts = [1, 2, 3, 4].map(attempt => ({
    attempt, started: true, outcome: 'unverified', evidence: [],
    checks: [{ step_id: 'read', check_id: 'count', comparison: 'eq', expected: 5, outcome: 'unverified', manual_by: 'Operator' }],
  }))
  const snapshot = { ...run, status: 'completed', retry_candidate: false, reparse_revision: 'saved',
    result: { issues: [], unknown: [], elapsed_ms: 5, runner_ms: 4,
      results: [{ ...run.selection.selected[0], revision: 4, target: 'host', outcome: 'unverified', attempts }] } }
  vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
    if (url.includes('/resolve?')) return Response.json({ revision: 4, steps: [] })
    if (!url.endsWith('/observe')) return Response.json(snapshot)
    writes.push(JSON.parse(String(init.body)))
    if (writes.length === 1) return Response.json({ error: 'Evidence unavailable.' }, { status: 409 })
    return Response.json({ ...snapshot, generation: 8, parser_revision: 'saved' })
  }))
  render(<Runs {...props} />)
  for (const label of (await screen.findAllByText(/Record manual check/)).slice(0, 3)) await user.click(label)
  for (const index of [0, 1, 2]) {
    await user.type(screen.getAllByLabelText('Action performed')[index], 'Count')
    await user.type(screen.getAllByLabelText('Actual observation')[index], String(index + 4))
    await user.type(screen.getAllByLabelText('Evidence or reference')[index], 'Log ' + (index + 1))
  }
  expect(screen.getByRole('button', { name: 'Save 3 observations together' })).toBeTruthy()
  await user.click(screen.getAllByRole('button', { name: 'Clear' })[1])
  const together = screen.getByRole('button', { name: 'Save 2 observations together' })
  await user.click(together)
  expect(await screen.findByText('Evidence unavailable.')).toBeTruthy()
  expect(screen.getByDisplayValue('4')).toBeTruthy()
  expect(screen.getByDisplayValue('6')).toBeTruthy()
  expect(screen.getByLabelText('Outcome').matches(':disabled')).toBe(true)
  expect(screen.queryByRole('button', { name: 'Retry eligible work' })).toBeNull()
  expect(screen.getByRole('button', { name: 'Reparse saved evidence' }).matches(':disabled')).toBe(true)
  const payload = { generation: 7, observations: [
    { ...observation, attempt: 1, action: 'Count', actual: 4, evidence: 'Log 1', judgment: null },
    { ...observation, attempt: 3, action: 'Count', actual: 6, evidence: 'Log 3', judgment: null },
  ] }
  expect(writes).toEqual([payload])
  await user.click(together)
  expect(await screen.findByText('saved')).toBeTruthy()
  expect(writes).toEqual([payload, payload])
  expect(screen.queryByText(/observations together/)).toBeNull()
  expect(screen.getByLabelText('Outcome').matches(':disabled')).toBe(false)
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({ dirty: false }))
})

it('opens the selected report snapshot and treats log contents as text', async () => {
  const user = userEvent.setup()
  const requests: string[] = []
  vi.stubGlobal('fetch', vi.fn(async (path: string) => {
    requests.push(path)
    return path.includes('/files/') ? new Response('<b>Event</b>') : Response.json({
      ...run, generation: 2, status: 'completed', files: ['summary.md', 'report.html', 'log.md'],
    })
  }))
  render(<Runs {...page({ run: 'r1' })} />)
  const report = await screen.findByRole('link', { name: 'Report HTML' })
  expect(report.getAttribute('href')).toBe('/api/projects/sample/runs/r1/files/v2/report.html')
  expect(requests).toHaveLength(1)
  await user.selectOptions(screen.getByLabelText('Report files'), '1')
  expect(report.getAttribute('href')).toBe('/api/projects/sample/runs/r1/files/report.html')
  await user.click(screen.getByRole('button', { name: 'View event log' }))
  const log = await screen.findByLabelText('Event log')
  expect(log.textContent).toBe('<b>Event</b>')
  expect(log.children).toHaveLength(0)
  expect(requests.at(-1)).toBe('/api/projects/sample/runs/r1/files/log.md')
})

it('offers recovery until the executor has accounted for interrupted work', async () => {
  const props = page({ run: 'r1' })
  const result = { state: 'interrupted', issues: [], unknown: [], results: [], elapsed_ms: 3, runner_ms: 2 }
  vi.stubGlobal('fetch', vi.fn()
    .mockResolvedValueOnce(Response.json({ ...run, status: 'interrupted', error: 'Worker disconnected' }))
    .mockResolvedValueOnce(Response.json({ ...run, status: 'interrupted', result, error: '' }))
    .mockResolvedValueOnce(Response.json({ ...run, status: 'interrupted', result, error: '' })))
  render(<Runs {...props} />)
  await userEvent.click(await screen.findByRole('button', { name: 'Recover' }))
  expect(await screen.findByText('Assignments · 0 of 0')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Recover' })).toBeNull()
})

it('does not offer to parse a run with only manual observations', async () => {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({
    ...run, status: 'completed', parser_revision: 'old-parser',
    result: { state: 'completed', issues: [], unknown: [], results: [], elapsed_ms: 3, runner_ms: 0 },
  })))
  render(<Runs {...page({ run: 'r1' })} />)
  expect(await screen.findByText('old-parser')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Reparse saved evidence' })).toBeNull()
  expect(screen.queryByText(/before release review/)).toBeNull()
})

it('requests a new report from saved evidence without starting a test', async () => {
  const writes: unknown[] = []
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit) => {
    if (init.method !== 'GET') writes.push({ path, body: JSON.parse(String(init.body)) })
    return Response.json({
      ...run, status: 'completed', reparse_revision: 'new-parser', parser_revision: writes.length ? 'new-parser' : 'old-parser',
      result: { state: 'completed', issues: [], unknown: [], results: [], elapsed_ms: 3, runner_ms: 2 },
    })
  }))
  render(<Runs {...page({ run: 'r1' })} />)
  expect(await screen.findByText(/before release review/)).toBeTruthy()
  await userEvent.click(await screen.findByRole('button', { name: 'Reparse saved evidence' }))
  expect(await screen.findByText('new-parser')).toBeTruthy()
  expect(screen.queryByText(/before release review/)).toBeNull()
  expect(writes).toEqual([{
    path: '/api/projects/sample/runs/r1/control', body: { action: 'reparse', generation: 7 },
  }])
})

it('links a hashed procedure to its original revision without counting any source case', async () => {
  const choice = { case_id: 'journey.sha256.hash', variant_id: 'default' }
  const props = page({ run: 'r1', case_id: choice.case_id, variant: 'default', target: 'host' })
  vi.stubGlobal('fetch', vi.fn(async (url: string) => Response.json(url.includes('/resolve?')
    ? { case_id: choice.case_id, variant: { id: 'default' }, revision: 2, steps: [] }
    : {
        ...run, selection: { ...run.selection, selected: [choice] }, status: 'completed',
        journey_sources: { [choice.case_id]: 'edit-and-read' },
        result: {
          issues: [], unknown: [], elapsed_ms: 5, runner_ms: 4,
          results: [{ ...choice, revision: 2, target: 'host', outcome: 'blocked', attempts: [] }],
        },
      })))
  render(<Runs {...props} />)
  expect(await screen.findByText('0 cases · 0 case variants · 1 procedure')).toBeTruthy()
  expect(props.setContext).toHaveBeenLastCalledWith(expect.objectContaining({
    case_id: undefined, variant: 'default', object_id: 'edit-and-read',
    filters: expect.objectContaining({ assignment_case: choice.case_id, assignment_target: 'host', target: '' }),
  }))
  expect(screen.queryByText(/Open case revision/)).toBeNull()
  await userEvent.click(screen.getByRole('button', { name: 'Open procedure revision 2' }))
  expect(props.navigate).toHaveBeenCalledWith('suites', { procedure: 'edit-and-read', revision: 'frozen' })
})
