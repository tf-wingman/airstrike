import { seconds } from '../duration'
import type { CatalogKind } from './Catalog'
import type { Tree } from '../suites/records'
import { References, type InventoryKind } from './Inventory'
import { Facts, list, Records, type Review } from './Records'

interface Obligation {
  id: string
  operation_id: string
  surface_ids: string[]
  suite: string
  actor: string
  variant: string
  initial_state: string
  event: string
  observation: string
  expected: string
  prohibited: string
  risk: string
  boundary: string
  method: string
  implementation: string
  observations: string[]
  purpose: string
  evidence: string[]
  existing_tests: string[]
  decision: 'include' | 'exclude' | 'defer' | 'needs_decision'
  required: boolean
  consequence: number
  direct_impact: boolean
  estimate_secs: number | null
  reason: string
  activate_when: string
  owner?: string
  repair_reference?: string
  selected: boolean
  selection_reason: string
}

export interface ScopeData {
  source_revision: string
  test_revision: string
  catalog_version: number
  budget: { max_cases: number; runner_secs: number; estimated_secs: number; unpriced: number }
  obligations: Obligation[]
  selected: string[]
  required_obligations: string[]
  gaps: string[]
}

interface Props {
  scope: ScopeData | null
  operations?: { id: string; title: string; surface_ids: string[] }[]
  surfaces?: { id: string }[]
  review: Review
  tree?: Pick<Tree, 'cases' | 'verified_obligations'>
  openCase: (id: string) => void
  reviewLinks: (id: string) => void
  open: (kind: InventoryKind | CatalogKind, id?: string) => void
}

const decisions = {
  exclude: 'Excluded',
  defer: 'Deferred',
  needs_decision: 'Needs a decision',
  include: 'Included',
}

function selection(item: Obligation) {
  if (item.decision !== 'include') return decisions[item.decision]
  return (item.required ? 'Required' : 'Optional') + (item.selected ? ' · selected' : ' · omitted')
}

export function Scope({ scope, operations, surfaces, review, tree, openCase, reviewLinks, open }: Props) {
  if (!scope) return <p className="notice">No scope decisions saved at this revision.</p>
  const { budget, obligations, selected, required_obligations: required } = scope
  const order = new Map(selected.map((id, index) => [id, index]))
  const missing = new Set(required.filter(id => !order.has(id)))
  const omitted = missing.size > 0 && review.filters.required === 'omitted'
  const known = new Set(obligations.map(row => row.id))
  const tasks = new Map(operations?.map(task => [task.id, task]))
  const earlierTask = (row: Obligation) =>
    operations && !tasks.has(row.operation_id) && row.decision === 'needs_decision'
  const earlier = obligations.filter(row => missing.has(row.id) && earlierTask(row)).length
  const interfaces = new Set(surfaces?.map(surface => surface.id))
  const absent = [...missing].filter(id => !known.has(id))
  // Display the backend's selection order. Never recalculate selection in the browser.
  const rows = omitted ? obligations.filter(row => missing.has(row.id))
    : [...obligations].sort((a, b) => (order.get(a.id) ?? selected.length) - (order.get(b.id) ?? selected.length))
  const filtered: Review = omitted ? {
    ...review, setFilters: next => review.setFilters({ ...next, required: 'omitted' }),
  } : review

  function detail(row: Obligation) {
    const matches = tree?.cases.filter(item => item.obligation_ids?.includes(row.id))
    const task = tasks.get(row.operation_id)
    const related = !task && operations?.filter(item => item.surface_ids.includes(row.operation_id))
    const present = row.surface_ids.filter(id => interfaces.has(id))
    const absent = row.surface_ids.filter(id => !interfaces.has(id))
    return (
      <Facts values={{
        Obligation: <code>{row.id}</code>,
        Operation: task ? <button className="link" onClick={() => open('operations', task.id)}>{task.title} · {task.id}</button>
          : <span><code>{row.operation_id}</code> · No matching task in this assessment</span>,
        ...(related && related.length > 0 && {
          'Tasks using the same interface': <div className="row">{related.map(item =>
            <button key={item.id} className="link" onClick={() => open('operations', item.id)}>{item.title}</button>)}</div>,
        }),
        Decision: decisions[row.decision], Reason: row.reason,
        'Budget decision': row.selection_reason || 'No selection recorded',
        ...(row.owner && { Owner: row.owner }),
        ...(row.repair_reference && { 'Repair reference': row.repair_reference }),
        ...(row.activate_when && { 'Revisit when': row.activate_when }),
        Priority: [row.required ? 'Required' : 'Optional', `Consequence ${row.consequence} of 5`,
          row.direct_impact ? 'Direct impact' : 'Indirect impact'].join(' · '),
        'Estimated cost': !row.estimate_secs ? 'No estimate' : seconds(row.estimate_secs) + ' per family, including setup and cleanup',
        Purpose: row.purpose, Suite: row.suite, Actor: row.actor, Variant: row.variant,
        'Initial state': row.initial_state, Event: row.event, Risk: row.risk, Boundary: row.boundary,
        Observation: row.observation, Expected: row.expected, Prohibited: row.prohibited,
        Method: row.method && <button className="link" onClick={() => open('methods', row.method)}>{row.method}</button>,
        Implementation: row.implementation && <button className="link" onClick={() => open('implementations', row.implementation)}>{row.implementation}</button>,
        Capabilities: list(row.observations), Evidence: list(row.evidence),
        ...(present.length > 0 && { Interfaces: <References ids={present} open={id => open('surfaces', id)} /> }),
        ...(absent.length > 0 && { 'Interfaces outside this inventory': list(absent) }),
        'Existing tests': <References ids={row.existing_tests} open={id => open('tests', id)} />,
        'Case descriptions': matches
          ? matches.length ? matches.map(item => {
            const links = tree?.verified_obligations?.[item.id]
            const verified = Array.isArray(links) && links.includes(row.id)
            return <div className="row" key={item.id}>
              <button className="link" onClick={() => openCase(item.id)}>{item.title} · r{item.revision}</button>
              <span>{verified ? 'Verified check links' : 'Unverified check links'}</span>
              <button className="link" aria-label={'Review links for ' + item.title}
                onClick={() => reviewLinks(item.id)}>Review links</button>
            </div>
          }) : 'No linked case at this revision'
          : 'Case links unavailable',
      }} />
    )
  }

  return (
    <section className="stack">
      <div>
        <h2>{selected.length} of {obligations.length} obligations selected</h2>
        <p className="muted">An obligation is a behavior to verify. One case can verify several behaviors.</p>
      </div>
      <Facts values={{
        Required: `${required.length - missing.size} of ${required.length} selected`,
        Budget: `${budget.max_cases} case families · ${seconds(budget.runner_secs)} of runner time`,
        Estimate: `${seconds(budget.estimated_secs)} total runner time · ${budget.unpriced} without a time estimate`,
        Inputs: <span>Source <code>{scope.source_revision || 'unknown'}</code> · Tests <code>{scope.test_revision || 'unversioned'}</code> · Catalog v{scope.catalog_version}</span>,
      }} />
      {missing.size > 0 && (
        <div className="notice row">
          <strong>Required work outside the selection · {missing.size}</strong>
          <button className="small" aria-pressed={omitted} onClick={() => {
            if (review.selected) review.select()
            review.setFilters(omitted ? {} : { required: 'omitted' })
          }}>{omitted ? 'Show all decisions' : 'Review omissions'}</button>
          {earlier > 0 && <span>Omissions from earlier tasks · {earlier}. Compare their expected effects with current tasks.
            The same behavior can appear twice.</span>}
          {absent.length > 0 && <details>
            <summary>Missing decision records · {absent.length}</summary>
            {list(absent)}
          </details>}
        </div>
      )}
      <Records key={omitted ? 'omitted' : 'all'} name="Scope decisions" review={filtered} rows={rows} id={row => row.id}
        title={row => [row.event || row.operation_id, row.variant].filter(Boolean).join(' · ')}
        summary={row => row.selected ? row.expected : row.decision === 'include' ? row.selection_reason || row.reason : row.reason}
        category={row => earlierTask(row) ? 'Needs a decision · earlier task' : selection(row)}
        groupLabel="decisions" details={detail} />
    </section>
  )
}
