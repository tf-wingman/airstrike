import { describe, expect, it } from 'vitest'
import type { Definition, Program, ProgramRole } from '../../generated'
import {
  agentManifest,
  extension,
  keyError,
  newAgent,
  newProgram,
  withProgram,
} from './definitions'

const base: Definition = {
  hosts: [],
  resources: [],
  dimensions: [],
  exclusions: [],
  actions: [],
  behaviors: [],
  cases: [],
  campaigns: [],
  agents: [],
  programs: [],
}
const role = {
  key: 'result_parser',
  ownership: 'default',
  kind: 'parser',
  name: 'Result Parser',
  caller: 'Results Coordinator',
  description: '',
  content: '{}',
  digest: '',
} as const satisfies ProgramRole

describe('Target program revisions', () => {
  it('allows shipped extensions and recovery procedures without unlocking core or scripted cases', () => {
    expect(extension(role)).toBe(true)
    expect(extension({ ...role, ownership: 'core' })).toBe(false)
    expect(extension({ ...role, ownership: 'target', kind: 'script' })).toBe(false)
    expect(extension({ ...role, ownership: 'target', kind: 'recovery' })).toBe(true)
  })

  it('clones into an inactive draft with a new key while preserving its role and contents', () => {
    const draft = newProgram(role, [])
    const source: Program = {
      ...draft,
      origin: 'approved',
      active: true,
      key: 'x'.repeat(64),
      content: 'custom',
    }
    const copy = newProgram(role, [source], source)
    expect(draft).toMatchObject({ active: false, parent: role.key, content: role.content })
    expect(copy).toMatchObject({ active: false, parent: source.key, content: source.content })
    expect(copy).not.toHaveProperty('origin')
    expect(keyError(copy.key, [source])).toBeUndefined()
    expect(keyError(source.key, [source])).toBeTruthy()
    expect(keyError('~new', [])).toBeTruthy()
    expect(keyError('x'.repeat(65), [])).toBeTruthy()
  })

  it('replaces only the matching binding, preserving unrelated settings and frozen definitions', () => {
    const first = { ...newProgram(role, []), active: true }
    const second = { ...first, key: 'another' }
    const oldRenderer: Program = { ...first, kind: 'renderer', key: 'old' }
    const before = { ...base, programs: [first, oldRenderer] }
    const next = withProgram(withProgram(before, second), { ...oldRenderer, key: 'new' })
    expect(next.programs.map((p) => [p.key, p.active])).toEqual([
      [first.key, true],
      ['old', false],
      ['another', true],
      ['new', true],
    ])
    const edited = withProgram(next, { ...second, name: 'renamed' })
    expect(edited.programs).toHaveLength(4)
    expect(edited.programs[2]?.name).toBe('renamed')
    expect(oldRenderer.active).toBe(true)
    expect(next.hosts).toBe(before.hosts)
  })
})

it('keeps multiple instances of the same role separate without changing model preferences', () => {
  const manifest: ProgramRole = {
    ...role,
    key: 'case_author',
    name: 'Case Author',
    ownership: 'agent',
    kind: 'agent',
  }
  if (!agentManifest(manifest)) throw new Error('Expected an Agent role')
  const first = newAgent(manifest, [])
  const second = newAgent(manifest, [first])
  const third = newAgent(manifest, [first, second])
  expect([first.key, second.key, third.key]).toEqual([
    'case_author',
    'case_author-2',
    'case_author-3',
  ])
  expect(third).toMatchObject({ role: 'case_author', model: 'gpt-6.1-sol', effort: 'high' })
})
