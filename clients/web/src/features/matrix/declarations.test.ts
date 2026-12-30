import { describe, expect, it } from 'vitest'
import type { Definition } from '../../generated'
import {
  blankEntries,
  newBehavior,
  newCase,
  newStep,
  references,
  suggestKey,
  updateEntries,
} from './declarations'

const read = { ...newBehavior('read'), key: 'read-ok', name: 'Can read' }
const test = { ...newCase(read), name: 'Read an item', key: 'basic-read' }

describe('editing a working declaration', () => {
  it('derives stable key suggestions without trailing punctuation', () => {
    expect(suggestKey('   Read / Open! ')).toBe('read-open')
    expect(suggestKey('a'.repeat(63) + ' test')).toHaveLength(63)
  })

  it('preserves the captured definition and ordering while adding, editing and removing', () => {
    const second = newBehavior('write')
    const original = [read, second]
    const next = updateEntries(original, read.key, { ...read, critical: true })
    expect(read.critical).toBe(false)
    expect(next[0]?.critical).toBe(true)
    expect(next[1]).toBe(second)
    expect(updateEntries(next, read.key, null)).toEqual([second])
    expect(updateEntries([read], undefined, second)).toEqual(original)
  })

  it('never replaces a different declaration through a stale or duplicate key', () => {
    expect(() => updateEntries([test], 'missing', null)).toThrow('no longer exists')
    expect(() => updateEntries([test], undefined, test)).toThrow('already in use')
    expect(() => updateEntries([test], test.key, { ...test, key: 'new' })).toThrow('cannot change')
  })

  it('lists deletion blockers once per dependent declaration', () => {
    const definition: Definition = {
      agents: [],
      programs: [],
      hosts: [],
      resources: [],
      actions: [],
      dimensions: [],
      behaviors: [read],
      cases: [{ ...test, steps: [...test.steps, newStep(test.steps, read)] }],
      exclusions: [{ ...blankEntries.exclusions, key: 'local', when: { platform: ['web'] } }],
      campaigns: [
        {
          key: 'smoke',
          name: 'Smoke',
          description: '',
          policy: 'regression',
          retired: false,
          behaviors: [read.key],
          cases: [],
          when: { platform: ['web'] },
        },
      ],
    }
    expect(references(definition, 'actions', 'read')).toEqual([
      'Expected behavior · Can read',
      'Case · Read an item',
    ])
    expect(references(definition, 'behaviors', read.key)).toEqual([
      'Case · Read an item',
      'Campaign · Smoke',
    ])
    expect(references(definition, 'dimensions', 'platform')).toEqual([
      'Exclusion · local',
      'Campaign · Smoke',
    ])
    expect(references(definition, 'cases', test.key)).toEqual([])
    definition.cases[0].steps[0] = {
      ...test.steps[0],
      task: {
        kind: 'command_map',
        routes: [
          { command: 'by-user', when: { role: ['user'] } },
          { command: 'by-owner', when: { role: ['owner'] } },
        ],
      },
    }
    expect(references(definition, 'dimensions', 'role')).toEqual(['Case · Read an item'])
  })

  it('starts a case from the selected behavior and avoids reusing a remaining step key', () => {
    const web = newCase({
      ...read,
      when: { platform: ['web'] },
      check: { ...read.check, field: 'http_status' },
    })
    expect(web.when).toEqual({ platform: ['web'] })
    expect(web.steps[0]).toMatchObject({
      key: 'step-1',
      action: 'read',
      behaviors: ['read-ok'],
      task: { kind: 'http' },
    })
    expect(newStep([newStep(web.steps)]).key).toBe('step-3')
    expect(newStep([], { ...read, check: { ...read.check, field: 'status' } }).task.kind).toBe(
      'command',
    )
    expect(newStep([], { ...read, expectation: 'not_applicable' }).behaviors).toEqual([])
  })
})
