// Reasons are part of the frozen plan or assessment digest. Translate only
// known engine messages for display. Leave user data and evidence untouched.
const reasons = new Map([
  ['No behavior declared for this action', 'No expected behavior declared for this operation'],
  [
    'Behavior does not apply to this configuration',
    'Expected behavior does not apply to this configuration',
  ],
  ['No enabled case implements this behavior', 'No enabled case implements this expected behavior'],
  ['Missing or conflicting planned checks', 'Missing or conflicting planned assertions'],
  ['Some required checks remain undecided', 'Some required assertions remain undecided'],
  ['Missing behavior in the plan', 'Missing expected behavior in the plan'],
])

export function displayReason(reason: string): string {
  return (
    reasons.get(reason) ??
    reason
      .replace(
        /^Additional checks for step dependencies \((\d+)\)$/,
        'Additional assertions for step dependencies ($1)',
      )
      .replace(
        /^No selected check needs these steps — /,
        'No selected assertion needs these steps — ',
      )
  )
}
