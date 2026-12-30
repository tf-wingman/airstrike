import type { Behavior, Definition, Step, Task, TestCase } from '../../generated'

export const sections = {
  actions: 'operation',
  behaviors: 'expected behavior',
  dimensions: 'parameter',
  exclusions: 'exclusion',
  cases: 'test case',
} as const

export type Section = keyof typeof sections
export type Entry<K extends Section = Section> = Definition[K][number]

export const keyPattern = '[a-zA-Z0-9][a-zA-Z0-9._\\-]{0,63}'

export function suggestKey(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 64)
    .replace(/^-|-$/g, '')
}

export function updateEntries<T extends { key: string }>(
  entries: T[],
  originalKey: string | undefined,
  next: T | null,
): T[] {
  if (originalKey === undefined) {
    if (!next) throw new Error('Choose a declaration to remove.')
    if (entries.some((entry) => entry.key === next.key))
      throw new Error('That key is already in use. Choose a unique key.')
    return [...entries, next]
  }
  if (!entries.some((entry) => entry.key === originalKey))
    throw new Error('The declaration no longer exists. Reopen this editor.')
  if (!next) return entries.filter((entry) => entry.key !== originalKey)
  if (next.key !== originalKey) throw new Error('A saved key cannot change.')
  return entries.map((entry) => (entry.key === originalKey ? next : entry))
}

export function references(definition: Definition, section: Section, key: string): string[] {
  const links: string[] = []
  const { behaviors, exclusions, cases, campaigns } = definition
  if (section === 'actions') {
    for (const behavior of behaviors)
      if (behavior.action === key) links.push(`Expected behavior · ${behavior.name}`)
  }
  if (section === 'dimensions') {
    for (const exclusion of exclusions)
      if (Object.hasOwn(exclusion.when, key)) links.push(`Exclusion · ${exclusion.key}`)
    for (const behavior of behaviors)
      if (Object.hasOwn(behavior.when, key)) links.push(`Expected behavior · ${behavior.name}`)
  }
  for (const test of cases) {
    if (
      (section === 'cases' && test.requires.includes(key)) ||
      (section === 'dimensions' &&
        (Object.hasOwn(test.when, key) ||
          test.steps.some(
            ({ task }) =>
              task.kind === 'command_map' &&
              task.routes.some(({ when }) => Object.hasOwn(when, key)),
          ))) ||
      (section === 'actions' && test.steps.some((step) => step.action === key)) ||
      (section === 'behaviors' && test.steps.some((step) => step.behaviors.includes(key)))
    )
      links.push(`Case · ${test.name}`)
  }
  for (const campaign of campaigns) {
    if (
      (section === 'cases' && campaign.cases.includes(key)) ||
      (section === 'behaviors' && campaign.behaviors.includes(key)) ||
      (section === 'dimensions' && Object.hasOwn(campaign.when, key))
    )
      links.push(`Campaign · ${campaign.name}`)
  }
  return links
}

const manual = { origin: 'manual', source: '' } as const

export function newBehavior(action: string): Behavior {
  return {
    key: '',
    name: '',
    action,
    description: '',
    when: {},
    expectation: 'allow',
    check: {
      field: 'exit_code',
      comparison: 'equals',
      value: '0',
      pointer: '',
      judge: '',
      rubric: '',
    },
    critical: false,
    ...manual,
  }
}

export function newTask(kind: Task['kind']): Task {
  switch (kind) {
    case 'agent':
      return { kind, agent: '', goal: '', rationale: '' }
    case 'browser':
      return { kind, url: '', steps: [], screenshot: false }
    case 'command':
      return { kind, command: '' }
    case 'command_map':
      return { kind, routes: [{ command: '', when: {} }] }
    case 'echo':
      return { kind, text: '', delay_ms: 0 }
    case 'http':
      return { kind, url: '', method: 'GET', body: '' }
    case 'script':
      return { kind, script: '' }
  }
}

export function requiresCheck({ expectation }: Behavior) {
  return expectation === 'allow' || expectation === 'refuse'
}

export function newStep(steps: Step[], behavior?: Behavior): Step {
  let index = steps.length + 1
  while (steps.some((step) => step.key === `step-${index}`)) index++
  const field = behavior?.check.field
  const kind = field === 'http_status' || field === 'body' ? 'http' : 'command'
  return {
    key: `step-${index}`,
    name: '',
    action: behavior?.action ?? '',
    behaviors: behavior && requiresCheck(behavior) ? [behavior.key] : [],
    requires: [],
    timeout_ms: 0,
    task: newTask(kind),
    parser: '',
  }
}

export function newCase(behavior?: Behavior): TestCase {
  return {
    key: '',
    name: '',
    description: '',
    when: behavior?.when ?? {},
    tags: [],
    labels: {},
    claims: {},
    hosts: [],
    requires: [],
    build: '',
    fixture: '',
    steps: [newStep([], behavior)],
    trials: 1,
    min_pass: 0,
    exclusive: false,
    disabled: false,
    ...manual,
  }
}

export const blankEntries = {
  actions: { key: '', name: '', description: '', precondition: '', ...manual },
  behaviors: newBehavior(''),
  cases: newCase(),
  dimensions: { key: '', name: '', values: [] },
  exclusions: { key: '', when: {}, reason: '', invalid: false },
} satisfies { [K in Section]: Entry<K> }
