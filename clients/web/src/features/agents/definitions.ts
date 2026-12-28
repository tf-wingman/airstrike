import type { Agent, AgentRole, Definition, Program, ProgramRole, Provider } from '../../generated'

export type AgentManifest = ProgramRole & { key: AgentRole }
export type Extension = ProgramRole & { kind: Program['kind'] }

export function agentManifest(role: ProgramRole): role is AgentManifest {
  return role.ownership === 'agent' && role.kind === 'agent'
}

export function extension(role: ProgramRole): role is Extension {
  if (role.ownership === 'target') return role.kind === 'recovery'
  return role.ownership === 'default' && ['collector', 'parser', 'renderer'].includes(role.kind)
}

export const providerName: Record<Provider, string> = { codex: 'Codex', opencode: 'OpenCode' }
export const preferredModel: Record<Provider, string> = {
  codex: 'gpt-6.1-sol',
  opencode: 'openai/gpt-6.1-sol',
}

export function keyError(key: string, taken: readonly { key: string }[]) {
  if (!/^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$/.test(key)) {
    return 'Use 1–64 letters, numbers, dots, underscores or hyphens. Start with a letter or number.'
  }
  if (taken.some((entry) => entry.key === key)) return 'This key is already in use.'
}

function newKey(base: string, taken: readonly { key: string }[]) {
  const keys = new Set(taken.map((entry) => entry.key))
  let key = base.slice(0, 64)
  for (let i = 2; keys.has(key); i++) {
    const suffix = '-' + i
    key = base.slice(0, 64 - suffix.length) + suffix
  }
  return key
}

export function newAgent(role: AgentManifest, agents: readonly { key: string }[]): Agent {
  return {
    name: role.name,
    key: newKey(role.key, agents),
    role: role.key,
    provider: 'codex',
    model: preferredModel.codex,
    effort: 'high',
    instructions: role.content,
    disabled: false,
  }
}

export function newProgram(role: Extension, programs: Program[], source?: Program): Program {
  return {
    name: source ? source.name + ' copy' : role.name + ' copy',
    key: newKey((source?.key ?? role.key) + '-copy', [...programs, role]),
    parent: source?.key ?? role.key,
    kind: role.kind,
    content: source?.content ?? role.content,
    active: false,
  }
}

export function replacedBy(program: Program, other: Program) {
  // Parsers are selected per step. The other extension points have one active binding.
  return (
    program.active &&
    program.kind !== 'parser' &&
    other.active &&
    program.kind === other.kind &&
    program.key !== other.key
  )
}

export function withProgram(base: Definition, program: Program): Definition {
  const programs = base.programs.map((other) =>
    replacedBy(program, other) ? { ...other, active: false } : other,
  )
  return { ...base, programs: upsert(programs, program) }
}

export function upsert<T extends { key: string }>(items: T[], item: T): T[] {
  if (!items.some((other) => other.key === item.key)) return [...items, item]
  return items.map((other) => (other.key === item.key ? item : other))
}

export function chatRole(role: AgentRole) {
  return [
    'coordinator',
    'discovery',
    'specification',
    'case_author',
    'program_author',
    'analyst',
  ].includes(role)
}
