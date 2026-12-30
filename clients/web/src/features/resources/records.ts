import type { Binding, Campaign, Coverage, Definition, Host, Resource } from '../../generated'

export type Entry = Host | Resource | Campaign

export function newHost(): Host {
  return {
    name: '',
    key: '',
    binding: '',
    transport: 'local',
    platform: '',
    architecture: '',
    build: false,
    test: true,
    labels: {},
    capacity: {},
    parallelism: 1,
    disabled: false,
    notes: '',
  }
}

export function newResource(host?: string): Resource {
  return {
    name: '',
    key: '',
    kind: '',
    hosts: host ? [host] : [],
    capacity: 1,
    unit: '',
    disabled: false,
    notes: '',
  }
}

export function newCampaign(): Campaign {
  return {
    name: '',
    key: '',
    description: '',
    policy: 'exhaustive',
    cases: [],
    behaviors: [],
    when: {},
    retired: false,
  }
}

export const policyNames: Record<Coverage, string> = {
  exhaustive: 'Exhaustive',
  pairwise: 'Pairwise',
  boundary: 'Boundary',
  regression: 'Regression',
  risk: 'Risk',
  change: 'Change',
}

export const policyHints: Record<Coverage, string> = {
  exhaustive: 'Cover every applicable combination in scope.',
  pairwise: 'Cover feasible pairs of parameter values for each expected behavior.',
  boundary: 'Use the first and last declared values of each parameter.',
  regression: 'Select cases tagged “regression”.',
  risk: 'Select critical expected behaviors and cases tagged “risk”.',
  change: 'Select cases tagged “change”. Authors mark the affected cases.',
}

export function slug(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 64)
    .replace(/^-|-$/g, '')
}

export function duplicate(source: Campaign, campaigns: Campaign[]): Campaign {
  const base = source.key.slice(0, 55) + '-copy'
  let key = base
  for (let i = 2; campaigns.some((c) => c.key === key); i++) {
    const suffix = '-' + i
    key = base.slice(0, 64 - suffix.length) + suffix
  }
  const copy = { ...source, key, name: (source.name || source.key) + ' copy', retired: false }
  // A new campaign does not inherit the source's approval or Agent ownership.
  delete copy.origin
  return copy
}

export function attached(resource: Resource, host: Host) {
  return resource.hosts.length === 0 || resource.hosts.includes(host.key)
}

// Remote profiles may report their platform only during a live probe.
export function profileConflict(host: Host, profile: Binding | undefined) {
  if (!profile) return ''
  const conflicts = (['transport', 'platform', 'architecture'] as const)
    .filter((key) => host[key] && profile[key] && host[key] !== profile[key])
    .map((key) => key + ' ' + profile[key])
  return conflicts.length
    ? 'Execution blocked. The profile expects ' + conflicts.join(' and ') + '.'
    : ''
}

export function toggle(values: string[], key: string) {
  return values.includes(key) ? values.filter((v) => v !== key) : [...values, key]
}

export function withFilter(filters: Campaign['when'], dimension: string, values: string[]) {
  const next = { ...filters }
  if (values.length) next[dimension] = values
  else delete next[dimension]
  return next
}

export function noun(item: Entry) {
  if ('transport' in item) return 'host'
  if ('policy' in item) return 'campaign'
  return 'resource'
}

function replace<T extends Entry>(list: T[], value: T, original?: Entry): T[] {
  if (!original) {
    if (list.some((item) => item.key === value.key))
      throw new Error('That key is already in use. Choose another key.')
    return [...list, value]
  }
  if (value.key !== original.key) throw new Error('The key cannot change after creation.')
  return list.map((item) => (item.key === original.key ? value : item))
}

export function save(base: Definition, value: Entry, original?: Entry): Definition {
  if (!value.name.trim()) throw new Error('Enter a name.')
  if (!/^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$/.test(value.key))
    throw new Error(
      'Use 1–64 letters, digits, periods, hyphens or underscores. Start with a letter or digit.',
    )
  if ('transport' in value) {
    if (!value.disabled && !value.build && !value.test)
      throw new Error('Select a build or test role.')
    if (value.binding && base.hosts.some((h) => h.key !== value.key && h.binding === value.binding))
      throw new Error('This profile already belongs to another host. Choose a different profile.')
    return { ...base, hosts: replace(base.hosts, value, original) }
  }
  if ('policy' in value) return { ...base, campaigns: replace(base.campaigns, value, original) }
  return { ...base, resources: replace(base.resources, value, original) }
}

export function references(base: Definition, value: Host | Resource) {
  if ('transport' in value) {
    return [
      ...base.resources
        .filter((r) => r.hosts.includes(value.key))
        .map((r) => 'Resource · ' + (r.name || r.key)),
      ...base.cases
        .filter((c) => c.hosts.includes(value.key))
        .map((c) => 'Case · ' + (c.name || c.key)),
    ]
  }
  return base.cases
    .filter((c) => Object.hasOwn(c.claims, value.key))
    .map((c) => 'Case · ' + (c.name || c.key))
}

export function remove(base: Definition, value: Host | Resource): Definition {
  // Deleting the last host from a selector would silently widen it to every host.
  if ('transport' in value && references(base, value).length)
    throw new Error('Update the linked records first, or disable this ' + noun(value) + '.')
  if ('transport' in value) return { ...base, hosts: base.hosts.filter((h) => h.key !== value.key) }
  return { ...base, resources: base.resources.filter((r) => r.key !== value.key) }
}

// Check the shape before allowing raw JSON back into controlled form fields.
// The server validates references, limits and grants on the captured revision.
function object(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function strings(value: unknown) {
  return Array.isArray(value) && value.every((el) => typeof el === 'string')
}

function validField(key: string, value: unknown, sample: unknown) {
  if (key === 'transport') return value === 'local' || value === 'ssh'
  if (key === 'policy') return typeof value === 'string' && Object.hasOwn(policyNames, value)
  if (Array.isArray(sample)) return strings(value)
  if (object(sample)) {
    if (!object(value)) return false
    if (key === 'when') return Object.values(value).every(strings)
    const type = key === 'capacity' ? 'number' : 'string'
    return Object.values(value).every((item) => typeof item === type)
  }
  return typeof value === typeof sample
}

export function parseDraft<T extends Entry>(text: string, sample: T): T {
  const value: unknown = JSON.parse(text)
  if (!object(value)) throw new Error('Enter a JSON object.')
  // Origin belongs to the saved record. Reviewing JSON must preserve even
  // the absent field on legacy declarations. The server handles actual edits.
  if (Object.hasOwn(value, 'origin') && value.origin !== (sample.origin ?? 'manual'))
    throw new Error('Origin is read-only. Keep its current value or leave it out.')
  if (sample.origin === undefined) delete value.origin
  else value.origin = sample.origin
  for (const key of Object.keys(value)) {
    if (!Object.hasOwn(sample, key)) throw new Error('Unknown field “' + key + '”.')
  }
  for (const [key, field] of Object.entries(sample)) {
    if (key === 'origin') continue
    if (!Object.hasOwn(value, key) || !validField(key, value[key], field))
      throw new Error('Check the value of “' + key + '”.')
  }
  return value as T
}
