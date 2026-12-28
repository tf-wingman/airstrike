import { describe, expect, it } from 'vitest'
import type { Definition } from '../../generated'
import {
  attached,
  duplicate,
  newCampaign,
  newHost,
  newResource,
  parseDraft,
  references,
  remove,
  save,
  slug,
  toggle,
  withFilter,
} from './records'

const host = { ...newHost(), name: 'Build VM', key: 'build-vm' }
const second = { ...newHost(), name: 'Test VM', key: 'test-vm' }
const resource = {
  ...newResource(host.key),
  name: 'Scratch',
  key: 'scratch',
  kind: 'disk',
  unit: 'GiB',
}
const campaign = { ...newCampaign(), key: 'release', name: 'Release' }
const base: Definition = {
  hosts: [host, second],
  resources: [resource],
  campaigns: [campaign],
  actions: [],
  behaviors: [],
  cases: [],
  dimensions: [],
  exclusions: [],
  agents: [],
  programs: [],
}

describe('target inventory revisions', () => {
  it('edits one record while preserving order and keeping other declarations intact', () => {
    const changed = { ...host, disabled: true }
    const next = save(base, changed, host)
    expect(next.hosts).toEqual([changed, second])
    expect(next.resources).toBe(base.resources)
    expect(base.hosts[0]?.disabled).toBe(false)
    expect(save(next, { ...newResource(), name: 'IP', key: 'ip' }).resources).toHaveLength(2)
  })

  it('protects stable, unique keys and rejects accidental replacements', () => {
    expect(slug('  Build / VM  3  ')).toBe('build-vm-3')
    expect(() => save(base, { ...host, key: 'new' }, host)).toThrow('cannot change')
    expect(() => save(base, host)).toThrow('already in use')
    expect(() => save(base, { ...campaign, key: '~new' })).toThrow('Start with')
    expect(() => save(base, { ...host, key: 'worker', test: false })).toThrow('role')
  })

  it('does not broaden a resource to all hosts when removing a host', () => {
    expect(attached(resource, second)).toBe(false)
    expect(references(base, host)).toEqual(['Resource · Scratch'])
    expect(() => remove(base, host)).toThrow('linked records')
    expect(remove(base, second).hosts).toEqual([host])
    const shared = { ...resource, hosts: [] }
    const next = save(base, shared, resource)
    expect(next.resources).toHaveLength(1)
    expect(attached(shared, host)).toBe(true)
    expect(attached(shared, second)).toBe(true)
    expect(remove(next, host).resources).toEqual([shared])
  })

  it('allows one shared record to be attached to an explicit subset', () => {
    const both = { ...resource, hosts: toggle(resource.hosts, second.key) }
    expect(attached(both, second)).toBe(true)
    expect(toggle(both.hosts, host.key)).toEqual([second.key])
    expect(resource.hosts).toEqual([host.key])
  })

  it('retains the dedication of a disabled host without an active role', () => {
    const paused = { ...host, binding: 'profile', disabled: true, test: false }
    const next = save(base, paused, host)
    expect(() => save(next, { ...second, binding: 'profile' }, second)).toThrow(
      'profile already belongs',
    )
    expect(next.hosts[0]).toEqual(paused)
  })
})

describe('campaign scope', () => {
  it('clearing a dimension removes the filter without changing the source', () => {
    const all = { mode: ['viewer'], platform: ['linux'] }
    expect(withFilter(all, 'mode', [])).toEqual({ platform: ['linux'] })
    expect(all.mode).toEqual(['viewer'])
  })

  it('copies retired selections into a new editable campaign with an unused key', () => {
    const source = { ...campaign, retired: true, cases: ['save'], when: { mode: ['viewer'] } }
    const copy = duplicate(source, [source])
    const next = duplicate(source, [source, copy])
    expect(next.key).toBe('release-copy-2')
    expect(next.cases).toEqual(source.cases)
    expect(next.when).toEqual(source.when)
    expect(next.retired).toBe(false)
    expect(source.retired).toBe(true)
    expect(save(base, next).campaigns).toHaveLength(2)
  })

  it('starts each duplicated campaign as manual without changing the source', () => {
    for (const origin of ['approved', 'inferred'] as const) {
      const source = { ...campaign, origin }
      expect(duplicate(source, [source])).not.toHaveProperty('origin')
      expect(source.origin).toBe(origin)
    }
  })
})

describe('advanced editor', () => {
  it('accepts the same declarations shown by the form', () => {
    for (const entry of [host, resource, campaign]) {
      expect(parseDraft(JSON.stringify(entry), entry)).toEqual(entry)
    }
  })

  it('preserves optional origins on review, including the original absence of the field', () => {
    for (const entry of [host, resource, campaign]) {
      const legacy = parseDraft(JSON.stringify({ ...entry, origin: 'manual' }), entry)
      expect(legacy).not.toHaveProperty('origin')
      for (const origin of ['manual', 'inferred', 'approved'] as const) {
        const saved = { ...entry, origin }
        expect(parseDraft(JSON.stringify(saved), saved)).toEqual(saved)
        expect(parseDraft(JSON.stringify(entry), saved)).toEqual(saved)
      }
    }
  })

  it('rejects attempts to grant or replace provenance in JSON', () => {
    for (const origin of ['inferred', 'approved', 'invalid', null]) {
      expect(() => parseDraft(JSON.stringify({ ...host, origin }), host)).toThrow('read-only')
    }
    expect(() =>
      parseDraft(JSON.stringify({ ...campaign, origin: 'manual' }), {
        ...campaign,
        origin: 'approved',
      }),
    ).toThrow('read-only')
  })

  it('rejects malformed fields before they can reach the form', () => {
    for (const [entry, invalid] of [
      [host, { transport: 'other' }],
      [resource, { hosts: [null] }],
      [host, { capacity: { ram: '1' } }],
      [campaign, { when: { mode: 'viewer' } }],
      [campaign, { policy: 'toString' }],
      [campaign, { name: {} }],
      [resource, { command: 'unrecognized' }],
    ] as const) {
      expect(() => parseDraft(JSON.stringify({ ...entry, ...invalid }), entry)).toThrow()
    }
  })
})
