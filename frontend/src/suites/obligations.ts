import type { CaseRecord } from './records'

interface Obligation {
  id: string
  required: boolean
  actor: string
  variant: string
  initial_state: string
  event: string
  observation: string
  expected: string
  prohibited: string
  method: string
  implementation: string
}

export interface Link {
  obligation_id: string
  variant_ids: string[]
  check_ids: string[]
}

export interface LinkReview {
  revision: string
  case_id: string
  case_revision: number
  selected: Obligation[]
  verified: boolean
  links: Link[]
  reason: string
}

// Keep old IDs visible for comparison. Only verified links can populate a
// selection automatically. The server validates the complete proposal on save.
export function linkChoices(record: CaseRecord, review: LinkReview) {
  const checks = (record.steps ?? []).filter(step => !step.cleanup)
    .flatMap(step => (step.checks ?? []).filter(c => c.required !== false))
  const ids = record.obligation_ids ?? []
  const removed = review.links.filter(link => !ids.includes(link.obligation_id))
  const rows = ids.map(id => {
    const obligation = review.selected.find(o => o.id === id)
    const previous = review.links.find(link => link.obligation_id === id)
    const variants = (record.variants ?? []).filter(v => !obligation?.required || v.required !== false)
    const unavailable = [
      ...previous?.variant_ids.filter(key => !variants.some(v => key === v.id)).map(key => 'Variant ' + key) ?? [],
      ...previous?.check_ids.filter(key => !checks.some(c => key === c.id)).map(key => 'Check ' + key) ?? [],
    ]
    const issue = !obligation ? 'Outside the selected scope. Update the obligation IDs on this case.'
      : obligation.method !== record.method || obligation.implementation !== record.implementation
        ? 'Change the case methods to ' + obligation.method + ' and ' + obligation.implementation + '.'
        : !variants.length ? 'Add a suitable variant to the case.' : ''
    const empty: Link = { obligation_id: id, variant_ids: [], check_ids: [] }
    const initial = review.verified && previous && !unavailable.length && !issue ? previous : empty
    return { id, obligation, previous, variants, unavailable, issue, initial }
  })
  return { checks, removed, rows }
}

export type Choice = ReturnType<typeof linkChoices>['rows'][number]
