// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Definition, Verdict } from '../../generated'
import { blankEntries, newBehavior } from './declarations'
import { MatrixGrid } from './Grid'
import type { Fact } from './projection'

afterEach(cleanup)
const definition: Definition = {
  hosts: [],
  resources: [],
  cases: [],
  campaigns: [],
  programs: [],
  agents: [],
  exclusions: [],
  dimensions: [
    { key: 'mode', name: 'Mode', values: ['a', 'b'] },
    { key: 'os', name: 'System', values: ['linux'] },
  ],
  actions: [{ ...blankEntries.actions, name: 'Read', key: 'read' }],
  behaviors: [
    { ...newBehavior('read'), key: 'name', name: 'Read name' },
    { ...newBehavior('read'), key: 'file', name: 'Read file' },
  ],
}

function fact(mode: string, behavior: string, verdict: Verdict): Fact {
  const key = mode + behavior
  return {
    key,
    behavior,
    action: 'read',
    config: { os: 'linux', mode },
    digest: '',
    reason: '',
    checks: [],
    disposition: 'selected',
    result: {
      obligation: key,
      verdict,
      reason: verdict === 'blocked' ? 'Host unavailable' : '',
      active: verdict === 'running',
      counts: { pass: 0, fail: 0, error: 0, blocked: 0, inconclusive: 0, not_run: 0, running: 0 },
    },
  }
}

const facts = [
  fact('a', 'name', 'pass'),
  fact('a', 'file', 'blocked'),
  fact('b', 'name', 'fail'),
  fact('b', 'file', 'running'),
]

describe('action matrix grid', () => {
  it('retains failure and activity while filtering whole rows', async () => {
    const user = userEvent.setup()
    const inspect = vi.fn()
    render(<MatrixGrid definition={definition} facts={facts} frozen inspect={inspect} />)
    const partial = screen.getByRole('button', {
      name: /Partial · 1 pass, 1 blocked · Host unavailable/,
    })
    expect(partial.tabIndex).toBe(0)
    await user.click(partial)
    await user.keyboard('{ArrowDown}')
    const active = screen.getByRole('button', { name: /Fail · Still running/ })
    expect(document.activeElement).toBe(active)
    await user.keyboard('{Enter}')
    expect(inspect).toHaveBeenLastCalledWith({
      action: 'read',
      configuration: { os: 'linux', mode: 'b' },
    })
    await user.selectOptions(screen.getByLabelText('Show rows containing'), 'running')
    expect(screen.queryByRole('button', { name: /Partial/ })).toBeNull()
    expect(screen.getByRole('button', { name: /Fail · Still running/ })).toBeTruthy()
    expect(within(screen.getByLabelText('Matrix status lights')).getByText('Not run')).toBeTruthy()
  })

  it('changes axes and keeps grouped selection addressable', async () => {
    const user = userEvent.setup()
    const inspect = vi.fn()
    render(<MatrixGrid definition={definition} facts={facts} frozen inspect={inspect} />)
    await user.selectOptions(screen.getByLabelText('Group rows'), 'os')
    await user.selectOptions(screen.getByLabelText('Group columns'), 'behavior')
    await user.click(screen.getByRole('button', { name: /Read name · os=linux · Fail/ }))
    await user.keyboard('{End}{Enter}')
    expect(inspect).toHaveBeenLastCalledWith({
      behavior: 'file',
      configuration: { os: 'linux' },
      view: expect.objectContaining({ axis: 'behavior', dimension: 'os' }),
    })
    await user.keyboard('{Home}{Enter}')
    expect(inspect).toHaveBeenLastCalledWith({
      behavior: 'name',
      configuration: { os: 'linux' },
      view: expect.objectContaining({ axis: 'behavior', dimension: 'os' }),
    })
  })

  it('shows mappings on the working view and recovers from an empty search', async () => {
    const user = userEvent.setup()
    render(<MatrixGrid definition={definition} facts={facts} frozen={false} inspect={vi.fn()} />)
    const table = screen.getByRole('table', { name: 'Working coverage' })
    const legend = within(screen.getByLabelText('Matrix status lights'))
    expect(legend.getByText('Mapped')).toBeTruthy()
    expect(legend.getByText('Missing case')).toBeTruthy()
    expect(legend.queryByText('Pass')).toBeNull()
    expect(within(table).getAllByText('Mapped')).toHaveLength(2)
    expect(within(table).queryByText('Fail')).toBeNull()
    await user.type(screen.getByRole('searchbox'), 'win')
    await user.click(screen.getByRole('button', { name: 'Clear filters' }))
    expect(screen.getByRole('table')).toBeTruthy()
  })

  it('uses singular labels and escapes terminal or bidi controls in grid reasons', () => {
    const item = fact('a', 'name', 'blocked')
    if (item.result) item.result.reason = 'Unavailable\u202e\x1b'
    render(<MatrixGrid definition={definition} facts={[item]} frozen inspect={vi.fn()} />)
    expect(screen.getByText('1 row · 1 planning record')).toBeTruthy()
    expect(screen.getByRole('button', { name: /Unavailable\\u202e\\x1b/ })).toBeTruthy()
  })
})

it('keeps explicit action gaps visible after expanding the behavior axis', async () => {
  const user = userEvent.setup()
  const inspect = vi.fn()
  const actions = [...definition.actions, { ...blankEntries.actions, key: 'write', name: 'Write' }]
  const gaps: Fact[] = actions.map((item) => ({
    key: item.key,
    action: item.key,
    behavior: '',
    config: {},
    disposition: 'unspecified',
    reason: 'No behavior declared',
    digest: '',
    checks: [],
  }))
  render(
    <MatrixGrid
      definition={{ ...definition, behaviors: [], actions }}
      frozen={false}
      inspect={inspect}
      facts={gaps}
    />,
  )
  await user.selectOptions(screen.getByLabelText('Group columns'), 'behavior')
  const gap = screen.getByRole('button', {
    name: /Write · No expected behavior · Default · Unspecified/,
  })
  expect(within(gap).getByText('–')).toBeTruthy()
  await user.click(gap)
  expect(inspect).toHaveBeenCalledWith({
    action: 'write',
    configuration: {},
    view: expect.objectContaining({ axis: 'behavior' }),
  })
  expect(
    screen.getByRole('button', { name: /Read · No expected behavior · Default · Unspecified/ }),
  ).toBeTruthy()
})
