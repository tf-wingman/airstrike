import { expect, it } from 'vitest'
import type { Incident } from '../../generated'
import { allowedCommands, ownerOnly, proposalInfo, validateNote } from './incidentCommands'

const proposal = 'Release the owned disposable helper after identity verification.'
const created = '2026-01-01T00:00:00Z'
const item: Incident = {
  target_id: 'alpha',
  id: 'incident1',
  run_id: 'run1',
  job_id: null,
  title: 'Cleanup',
  detail: 'Worker stopped',
  resolution: '',
  revision: 3,
  status: 'awaiting_approval',
  proposal,
  created_at: created,
  updated_at: created,
  actions: [
    {
      actor: 'Solver',
      command: 'propose',
      note: proposal,
      created_at: created,
      target_revision: 6,
      request_id: null,
      digest: 'receipt',
    },
  ],
}

it('uses exact receipt and revision and expires at the 24-hour boundary', () => {
  const expires = Date.parse(created) + 86400000
  expect(proposalInfo(item, 6, expires - 1).issue).toBeUndefined()
  expect(proposalInfo(item, 6, expires).issue).toContain('expired')
  expect(proposalInfo(item, 7, expires - 1).issue).toContain('changed')
  expect(proposalInfo({ ...item, proposal: 'Other' }, 6, expires - 1).mismatch).toBe(true)
})

it('limits terminal incidents to review and notes and reserves sensitive operations for owners', () => {
  expect(allowedCommands('resolved')).toEqual(['note', 'review'])
  expect(allowedCommands('dismissed')).toEqual(['note', 'review'])
  expect(allowedCommands('open')).not.toContain('approve')
  expect(allowedCommands('awaiting_approval').filter(ownerOnly)).toEqual(['approve', 'deny'])
  expect(allowedCommands('approved').filter(ownerOnly)).toEqual(['resolve', 'dismiss'])
  expect(validateNote('✓'.repeat(3000))).toContain('8 KiB')
  expect(validateNote('line 1\nline 2')).toBeUndefined()
  expect(validateNote('unsafe\x1b')).toBeTruthy()
})
