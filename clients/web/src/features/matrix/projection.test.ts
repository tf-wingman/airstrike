import { describe, expect, it } from 'vitest'
import type { Cell, Obligation, Verdict } from '../../generated'
import { attachResults, groupRows, matchingFacts, readSelection, summarize } from './projection'

function obligation(key: string): Obligation {
  return {
    key,
    behavior: key,
    action: 'read',
    config: {},
    digest: '',
    reason: '',
    checks: [],
    disposition: 'selected',
  }
}

function cell(key: string, verdict: Verdict): Cell {
  return {
    obligation: key,
    verdict,
    reason: '',
    active: verdict === 'running',
    counts: { pass: 0, fail: 0, error: 0, blocked: 0, inconclusive: 0, not_run: 0, running: 0 },
  }
}

describe('status lights', () => {
  it.each([
    [['pass', 'pass'], 'pass', false],
    [['pass', 'blocked'], 'partial', false],
    [['not_run', 'not_run'], 'not_run', false],
    [['not_run', 'pass'], 'partial', false],
    [['error', 'running'], 'running', true],
    [['blocked', 'blocked'], 'blocked', false],
    [['running', 'fail'], 'fail', true],
    [[], 'empty', false],
  ] satisfies [Verdict[], string, boolean][])('summarizes %j as %s', (states, state, active) => {
    const facts = states.map((value, index) => ({
      ...obligation(String(index)),
      result: cell(String(index), value),
    }))
    expect(summarize(facts, true)).toMatchObject({ state, active })
  })

  it('keeps active work visible for an already-failed obligation', () => {
    const facts = attachResults([obligation('a')], [{ ...cell('a', 'fail'), active: true }])
    expect(summarize(facts, true)).toMatchObject({ state: 'fail', active: true })
  })

  it('neither converts planning facts to results nor assumes an absent verdict means not run', () => {
    const facts = attachResults(
      [obligation('one'), { ...obligation('two'), disposition: 'excluded' }],
      [cell('two', 'pass')],
    )
    expect(summarize(facts, true)).toMatchObject({
      state: 'unavailable',
      selected: 1,
      breakdown: '1 result unavailable, 1 excluded',
    })
    expect(summarize(facts, false)).toMatchObject({
      state: 'mapped',
      selected: 1,
      breakdown: '1 mapped, 1 excluded',
    })
    expect(summarize(facts.slice(1), true)).toMatchObject({ state: 'excluded', selected: 0 })
  })
})

describe('pivot and deep link', () => {
  const facts = [
    { ...obligation('one'), config: { os: 'unix', state: 'new' } },
    { ...obligation('two'), config: { state: 'new', os: 'unix' } },
    { ...obligation('three'), config: { os: 'unix', state: 'open' } },
  ]
  it('distinguishes a named variant from a superset with the same behavior', () => {
    const selection = { matrix: 'docs', action: 'read', configuration: { os: 'unix' } }
    const exact = { ...obligation('one'), config: selection.configuration }
    expect(matchingFacts([exact, ...facts], selection)).toEqual([exact])
    expect(matchingFacts(facts, { ...selection, configuration: {} })).toEqual([])
    expect(readSelection(JSON.stringify(selection))).toEqual(selection)
    expect(readSelection(JSON.stringify({ ...selection, matrix: 9 }))).toBeNull()
  })
  it('matches results by obligation key across axes without inflating counts', () => {
    const matched = attachResults(facts, [cell('three', 'pass'), cell('two', 'fail')])
    const rows = groupRows(matched, 'behavior', '')
    expect(rows).toHaveLength(2)
    expect(rows[0].columns.get('two')?.[0].result?.verdict).toBe('fail')
    const group = groupRows(matched, 'action', 'os')
    expect(group).toHaveLength(1)
    expect(group[0].columns.get('read')).toEqual(matched)
    expect(matchingFacts(matched, { action: 'read', configuration: group[0].config })).toEqual(
      matched,
    )
  })

  it('handles a behavior link or a pinned configuration and rejects malformed values', () => {
    expect(readSelection('one')).toEqual({ behavior: 'one' })
    const selected = readSelection(
      JSON.stringify({ behavior: 'three', configuration: { state: 'open' } }),
    )
    expect(selected && matchingFacts(facts, selected)).toEqual([facts[2]])
    expect(readSelection('{"behavior":"three","configuration":[1]}')).toBeNull()
    expect(readSelection('{"action":{}}')).toBeNull()
    expect(readSelection('{')).toBeNull()
  })
})
