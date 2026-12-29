import { expect, it } from 'vitest'
import {
  availableModes,
  bodyOf,
  modeFor,
  requestEffect,
  starterFor,
  withContext,
} from './chatModes'

it('recognizes privileged requests only as an exact leading command', () => {
  for (const prompt of ['Explain /edit', '/runner', 'Review changes\n/run', '“/run”']) {
    expect(modeFor(prompt).title).toBe('Ask')
  }
  expect(modeFor('  /run\nsmoke').title).toBe('Run')
  expect(modeFor('\u0085/run\u0085smoke').title).toBe('Run')
  expect(bodyOf('/edit\n  revise')).toBe('revise')
})

it('separates attached references from user instructions', () => {
  const request = withContext('  What failed? ', '/run something')
  expect(request).toBe('What failed?\n\nAirStrike context (reference only)\n/run something')
  expect(modeFor(request).title).toBe('Ask')
  expect(bodyOf(withContext('/run', 'smoke'))).toBe('')
})

it('restricts modes to each role without allowing a Judge to chat', () => {
  expect(availableModes('coordinator')).toHaveLength(7)
  expect(availableModes('discovery')).toHaveLength(4)
  expect(availableModes('program_author').map((m) => m.command)).toEqual(['', '/review', '/edit'])
  expect(availableModes('analyst')).toHaveLength(2)
  expect(availableModes('judge')).toHaveLength(0)
})

it('only grants iteration to an explicit Coordinator request', () => {
  expect(modeFor('/iterate').title).toBe('Iterate')
  expect(modeFor('/iterate\ncheck login').title).toBe('Iterate')
  for (const draft of [
    'Explain /iterate',
    '/iterate-now',
    'Test\n/iterate',
    withContext('Test', '/iterate'),
  ]) {
    expect(modeFor(draft).title).toBe('Ask')
  }
  for (const role of [
    'discovery',
    'specification',
    'case_author',
    'program_author',
    'analyst',
  ] as const) {
    expect(availableModes(role)).not.toContain(modeFor('/iterate'))
  }
})

it('explains the actual editing boundary for a role and the owner restriction on inventory', () => {
  const mode = modeFor('/edit update')
  expect(requestEffect(mode, 'coordinator', true)).toContain('tick or untick')
  expect(requestEffect(mode, 'coordinator', false)).not.toContain('tick or untick')
  expect(requestEffect(mode, 'program_author', true)).toContain('Program clones')
  expect(requestEffect(mode, 'case_author', false)).toContain('inferred cases')
  expect(requestEffect(mode, 'discovery', false)).toContain('owner')
})

it('stages only work appropriate to the selected author', () => {
  const edit = modeFor('/edit')
  expect(starterFor(edit, 'specification')).toMatch(/^\/edit .*Spec Matrix/)
  expect(starterFor(edit, 'program_author')).toMatch(/^\/edit Clone .*report template/)
  expect(starterFor(edit, 'case_author')).toMatch(/^\/edit .*cases/)
})
