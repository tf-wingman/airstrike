import type { Definition, Obligation, TestCase } from '../../generated'
import { matchesCase } from './case-link'

// The planner has already checked the behavior's applicability. A missing
// obligation can still have an implementation that is deliberately disabled.
export function disabledCaseLookup(definition: Definition, host?: string) {
  const byBehavior = new Map<string, TestCase[]>()
  for (const test of definition.cases) {
    if (!test.disabled || (host && test.hosts.length && !test.hosts.includes(host))) continue
    for (const key of new Set(test.steps.flatMap((step) => step.behaviors))) {
      const matches = byBehavior.get(key) ?? []
      matches.push(test)
      byBehavior.set(key, matches)
    }
  }
  return (fact: Obligation) =>
    fact.disposition === 'missing' &&
    !!byBehavior.get(fact.behavior)?.some((test) => matchesCase(test, fact.config))
}
