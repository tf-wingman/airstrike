import type { Definition } from '../../generated'

export const sections = {
  hosts: 'Hosts',
  resources: 'Resources',
  dimensions: 'Parameters',
  matrices: 'Spec Matrices',
  exclusions: 'Exclusions',
  actions: 'Operations',
  behaviors: 'Expected behaviors',
  cases: 'Test Cases',
  campaigns: 'Campaigns',
  agents: 'Agents',
  programs: 'Programs',
} satisfies Record<keyof Definition, string>

type Section = keyof Definition
const sectionKeys = Object.keys(sections) as Section[]

// Each supplied collection replaces its counterpart. Omitted collections
// retain the exact objects from the revision the user started editing.
export function parseDefinition(text: string, base: Definition): Definition {
  const input: unknown = JSON.parse(text)
  if (!input || typeof input !== 'object' || Array.isArray(input) || !Object.keys(input).length) {
    throw new Error('Provide a JSON object with at least one definition collection.')
  }
  for (const [section, entries] of Object.entries(input)) {
    if (!Object.hasOwn(sections, section)) throw new Error(`Unknown collection “${section}”.`)
    if (!Array.isArray(entries)) throw new Error(`Provide an array for ${section}.`)
    const seen = new Set<string>()
    for (const [index, entry] of entries.entries()) {
      if (typeof entry?.key !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$/.test(entry.key)) {
        throw new Error(`Entry ${index + 1} in ${section} needs a valid key.`)
      }
      if (seen.has(entry.key)) throw new Error(`Duplicate key “${entry.key}” in ${section}.`)
      seen.add(entry.key)
    }
  }
  // Rust validates individual fields, grants and cross-record references.
  return { ...base, ...input }
}

export type Change = {
  section: Section
  key: string
  kind: 'Added' | 'Removed' | 'Changed' | 'Reordered'
  before?: unknown
  after?: unknown
}

function stableJson(value: unknown) {
  return JSON.stringify(value, (_, item) => {
    if (!item || typeof item !== 'object' || Array.isArray(item)) return item
    return Object.fromEntries(
      Object.keys(item)
        .sort()
        .map((key) => [key, item[key]]),
    )
  })
}

export function changesBetween(current: Definition, proposed: Definition): Change[] {
  const changes: Change[] = []
  for (const section of sectionKeys) {
    if (current[section] === proposed[section]) continue
    const previous = new Map((current[section] ?? []).map((entry) => [entry.key, entry] as const))
    const next = new Map((proposed[section] ?? []).map((entry) => [entry.key, entry] as const))
    for (const [key, before] of previous) {
      const after = next.get(key)
      if (!after) changes.push({ section, key, kind: 'Removed', before })
      else if (stableJson(before) !== stableJson(after))
        changes.push({ section, key, kind: 'Changed', before, after })
    }
    for (const [key, after] of next) {
      if (!previous.has(key)) changes.push({ section, key, kind: 'Added', after })
    }
    const before = [...previous.keys()].filter((key) => next.has(key))
    const after = [...next.keys()].filter((key) => previous.has(key))
    if (before.some((key, index) => key !== after[index])) {
      changes.push({ section, key: 'Record order', kind: 'Reordered', before, after })
    }
  }
  return changes
}

export function needsOwner(changes: Change[]) {
  return changes.some((change) => change.section === 'hosts' || change.section === 'resources')
}
