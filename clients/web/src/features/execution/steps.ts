import type { Assignment, Step, TestCase } from '../../generated'

// Match planner::active_steps when inspecting a frozen assignment. A case
// used exclusively as a prerequisite can have no checks of its own.
export function activeSteps(test: TestCase, assignment?: Assignment): Step[] {
  if (!assignment?.checks.length) return test.steps
  const needed = new Set(assignment.checks.map((check) => check.step))
  const selected: Step[] = []
  for (let index = test.steps.length - 1; index >= 0; index--) {
    const step = test.steps[index]
    const procedure = !step.behaviors.length && step.task.kind !== 'agent'
    if (procedure || needed.has(step.key)) {
      selected.push(step)
      for (const key of step.requires) needed.add(key)
    }
  }
  return selected.reverse()
}

export function steps(test?: TestCase, assignment?: Assignment) {
  const plan = []
  if (test?.build) plan.push({ key: '_build', name: 'Build', kind: 'setup' })
  if (test?.fixture) plan.push({ key: '_fixture', name: 'Prepare fixture', kind: 'setup' })
  for (const step of test ? activeSteps(test, assignment) : [])
    plan.push({ key: step.key, name: step.name || step.key, kind: step.task.kind })
  return plan
}
