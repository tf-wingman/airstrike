import type { Assignment, Run } from '../../generated'

// A case can have several jobs in a single run. Resolve the exact assignment
// when following a check, while keeping ordinary run links short and valid.
export function caseLink(run: Run, assignment?: Assignment): string {
  if (
    !assignment ||
    !run.plan.assignments.some(
      (item) => item.case === assignment.case && item.key !== assignment.key,
    )
  )
    return run.id
  return JSON.stringify({ run: run.id, assignment: assignment.key })
}

export function readCaseLink(raw?: string): { run?: string; assignment?: string } | null {
  if (!raw || !raw.startsWith('{')) return { run: raw }
  try {
    const { run, assignment } = JSON.parse(raw)
    if (typeof run === 'string' && run && typeof assignment === 'string' && assignment)
      return { run, assignment }
  } catch {
    return null
  }
  return null
}
