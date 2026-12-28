import type { Incident, IncidentCommand, IncidentStatus } from '../../generated'

export const commands: Record<IncidentCommand, { label: string; field: string; effect: string }> = {
  note: {
    label: 'Add note',
    field: 'Note',
    effect: 'Add an observation to the incident timeline.',
  },
  investigate: {
    label: 'Ask Solver to investigate',
    field: 'New evidence',
    effect:
      'Request deterministic diagnostics and a read-only Solver assessment. This can call a model. Repeat only with new evidence.',
  },
  propose: {
    label: 'Propose an action',
    field: 'Requested action',
    effect:
      'Describe the effect, risks, rollback and verification for the owner. The proposal is valid for 24 hours.',
  },
  approve: {
    label: 'Approve proposal',
    field: 'Decision note',
    effect:
      'Authorize this manual proposal only. Approval cannot run commands, expand access or release quarantined resources.',
  },
  deny: {
    label: 'Deny proposal',
    field: 'Decision note',
    effect: 'Return this incident to open and keep the original evidence.',
  },
  resolve: {
    label: 'Resolve incident',
    field: 'Verification performed',
    effect:
      'Record independent verification. After identity checks, AirStrike can release resources quarantined for this job.',
  },
  dismiss: {
    label: 'Dismiss incident',
    field: 'Reason for dismissal',
    effect: 'Close without a remedy. Quarantined work cannot be dismissed.',
  },
  review: {
    label: 'Request incident review',
    field: 'New evidence',
    effect:
      'Ask an independent Incident Reviewer to assess recurrence and suggest a deterministic remedy. This can call a model. No suggestion is activated.',
  },
}

export function allowedCommands(status: IncidentStatus): IncidentCommand[] {
  switch (status) {
    case 'awaiting_approval':
      return ['approve', 'deny', 'note', 'review']
    case 'open':
    case 'investigating':
      return ['note', 'investigate', 'propose', 'resolve', 'dismiss', 'review']
    case 'approved':
      return ['note', 'resolve', 'dismiss', 'review']
    case 'resolved':
    case 'dismissed':
      return ['note', 'review']
  }
}

export function ownerOnly(command: IncidentCommand) {
  return ['approve', 'deny', 'resolve', 'dismiss'].includes(command)
}

export function requiresNote(command: IncidentCommand) {
  return ['note', 'propose', 'resolve', 'dismiss'].includes(command)
}

export function validateNote(note: string) {
  if (
    new TextEncoder().encode(note).length > 8192 ||
    /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(note)
  ) {
    return 'Use plain text up to 8 KiB.'
  }
}

export function proposalInfo(incident: Incident, revision: number, now: number) {
  const entry = incident.actions.findLast((item) => item.command === 'propose')
  const expires = entry ? Date.parse(entry.created_at) + 24 * 60 * 60 * 1000 : NaN
  const mismatch = !entry || !incident.proposal || entry.note !== incident.proposal
  let issue: string | undefined
  if (mismatch)
    issue = 'The recorded proposal no longer matches the incident. Refresh before deciding.'
  else if (entry.target_revision !== revision)
    issue = 'The Target revision changed. Deny this proposal and request a fresh one.'
  else if (!entry.digest || !Number.isFinite(expires))
    issue = 'Missing proposal receipt. Request a fresh proposal.'
  else if (now >= expires)
    issue = 'This approval window expired. Deny the proposal and request a fresh one.'
  return { entry, expires, issue, mismatch }
}
