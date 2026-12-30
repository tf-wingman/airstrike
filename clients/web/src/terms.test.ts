import { expect, it } from 'vitest'
import { displayReason } from './terms'

it.each([
  ['No behavior declared for this action', 'No expected behavior declared for this operation'],
  ['Missing or conflicting planned checks', 'Missing or conflicting planned assertions'],
  [
    'Additional checks for step dependencies (12)',
    'Additional assertions for step dependencies (12)',
  ],
  [
    'No selected check needs these steps — check-action',
    'No selected assertion needs these steps — check-action',
  ],
])('explains frozen reasons using the current terms for %s', (saved, label) => {
  expect(displayReason(saved)).toBe(label)
})

it('preserves arbitrary text, including older terminology in evidence', () => {
  const raw = 'Driver returned "Missing behavior in the plan". Keep the check.'
  expect(displayReason(raw)).toBe(raw)
})
