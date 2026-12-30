import type { AgentRole, Definition, Origin } from '../../generated'
import { chatRole } from './definitions'

export const referenceMarker = '\n\nAirStrike context (reference only)\n'

export const modes = [
  {
    command: '',
    title: 'Ask',
    effect: 'Read-only conversation',
    example: 'Summarize changes and unresolved issues from the last three runs.',
  },
  {
    command: '/review',
    title: 'Review',
    effect: 'Read-only review of this Target and recorded runs',
    example: 'Review our test architecture. Which important workflows lack coverage?',
  },
  {
    command: '/discover',
    title: 'Discover',
    effect: 'The Agent can read registered sources and add inferred testing details.',
    example:
      'Read this Target and add the resources, Spec Matrices and expected behaviors for its main workflows.',
  },
  {
    command: '/edit',
    title: 'Edit',
    effect: 'The Agent can change this Target’s working definitions for future plans.',
    example: 'Refine the existing cases to cover the most important happy path.',
  },
  {
    command: '/approve',
    title: 'Approve',
    effect:
      'Approve one detail without a model call. Approval grants no permissions and activates nothing.',
    example: 'expected_behavior ',
  },
  {
    command: '/run',
    title: 'Run',
    effect: 'The Coordinator can revise the suite and start one run on this Target.',
    example: 'Prepare and run a small deterministic smoke test of the primary workflow.',
  },
  {
    command: '/iterate',
    title: 'Iterate',
    effect:
      'Goal optional. Use repeat-safe fixtures only. The Coordinator can revise and run a scoped test, wait for evidence, then add useful deterministic assertions and repeat the same steps once. One reply confirms launches. Interrupt stops iteration. Manage accepted jobs in Runs.',
    example: 'Test one repeat-safe workflow and improve its assertions if the run reveals a gap.',
  },
] as const

export type Mode = (typeof modes)[number]

export function availableModes(role: AgentRole) {
  if (!chatRole(role)) return []
  return modes.filter(({ command }) => {
    if (command === '/run' || command === '/iterate' || command === '/approve')
      return role === 'coordinator'
    if (command === '/discover') return role === 'coordinator' || role === 'discovery'
    if (command === '/edit') return role !== 'analyst'
    return true
  })
}

export function modeFor(draft: string): Mode {
  // Match Rust char::is_whitespace, including U+0085, before displaying the effect.
  const prefix = draft
    .trim()
    .split(referenceMarker, 1)[0]
    .match(/\P{White_Space}+/u)?.[0]
  return modes.find((mode) => mode.command === prefix) ?? modes[0]
}

export function draftFor(mode: Mode, body: string) {
  if (mode.command) return mode.command + ' ' + body
  // Switching to Ask must keep nested commands in the request as quoted text.
  return modeFor(body).command ? '“' + body + '”' : body
}

export function starterFor(mode: Mode, role: AgentRole) {
  if (mode.command === '/edit') {
    if (role === 'specification')
      return draftFor(
        mode,
        'Define a Spec Matrix for the main workflow with parameters, operations and expected behaviors. Preserve existing coverage.',
      )
    if (role === 'program_author')
      return draftFor(
        mode,
        'Clone the default report template and include {{verdict}} in the title. Keep the clone inactive.',
      )
  }
  return draftFor(mode, mode.example)
}

export function bodyOf(draft: string) {
  const request = draft.trim().split(referenceMarker, 1)[0]
  const command = modeFor(draft).command
  return request
    .slice(request.indexOf(command) + command.length)
    .replace(/^\p{White_Space}+/u, '')
    .trim()
}

export function withContext(draft: string, context: string) {
  return draft.trim() + (context ? referenceMarker + context : '')
}

// Previously approved entries can still be acknowledged idempotently, even after binding.
function endorsable(origin: Origin | undefined, ready = true) {
  return origin === 'approved' || (origin === 'inferred' && ready)
}

// Keep selectors on the original keys for existing drafts and older servers.
const aliases = new Map([
  ['operation', 'action'],
  ['expected_behavior', 'behavior'],
  ['expected-behavior', 'behavior'],
  ['parameter', 'dimension'],
])

export function approvalKind(token: string) {
  return aliases.get(token) ?? token
}

export const approvalNames = new Map([
  ['action', 'Operation'],
  ['behavior', 'Expected behavior'],
  ['dimension', 'Parameter'],
  ['case', 'Test case'],
  ['matrix', 'Spec Matrix'],
])

export function approvalChoices(definition: Definition, owner: boolean) {
  const suite = [
    ...definition.actions.map((entry) => ({ kind: 'action', entry })),
    ...definition.behaviors.map((entry) => ({ kind: 'behavior', entry })),
    ...definition.cases.map((entry) => ({ kind: 'case', entry })),
  ]
  if (!owner) return suite
  return [
    ...suite,
    ...definition.hosts
      .filter((e) => endorsable(e.origin, !e.binding))
      .map((entry) => ({ kind: 'host', entry })),
    ...definition.resources
      .filter((e) => endorsable(e.origin, e.disabled))
      .map((entry) => ({ kind: 'resource', entry })),
    ...definition.dimensions
      .filter((e) => endorsable(e.origin))
      .map((entry) => ({ kind: 'dimension', entry })),
    ...(definition.matrices ?? [])
      .filter((e) => endorsable(e.origin))
      .map((entry) => ({ kind: 'matrix', entry })),
    ...definition.campaigns
      .filter((e) => endorsable(e.origin, !e.retired))
      .map((entry) => ({ kind: 'campaign', entry })),
    ...definition.programs
      .filter((e) => endorsable(e.origin, !e.active))
      .map((entry) => ({ kind: 'program', entry })),
  ]
}

// Corresponds to the server's authoring scope for a single authenticated turn.
export function requestEffect(mode: Mode, role: AgentRole, owner: boolean) {
  if (mode.command === '/approve') {
    return (
      mode.effect +
      (owner
        ? ' Owners can also endorse inferred drafts for unbound Hosts, disabled Resources, parameters, Spec Matrices, non-retired campaigns and inactive Programs.'
        : ' Choose an operation, expected behavior or test case. Other drafts require a Target owner.')
    )
  }
  if (mode.command === '/discover') {
    return (
      mode.effect + (owner ? ' New Hosts remain unbound.' : ' Inventory changes require an owner.')
    )
  }
  if (mode.command === '/edit') {
    switch (role) {
      case 'coordinator':
        return (
          'Can add Spec Matrices, campaigns and Program clones or revise and remove inferred operations, expected behaviors and test cases.' +
          (owner ? ' Can tick or untick applicable cells in unapproved matrices.' : '')
        )
      case 'discovery':
        return owner
          ? 'Can add resource requirements and matrix entries.'
          : 'Can add matrix entries. Only an owner can add inventory.'
      case 'specification':
        return 'Can add parameters and Spec Matrices or revise and remove inferred operations and expected behaviors.'
      case 'case_author':
        return 'Can add campaigns and change or remove inferred cases.'
      case 'program_author':
        return 'Can add Program clones. Only a human can activate recovery procedures.'
    }
  }
  return mode.effect
}
