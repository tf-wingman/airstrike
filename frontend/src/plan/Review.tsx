import type { Navigate } from '../types'
import { implementation, type Tree } from '../suites/records'
import { answerId, References, type InventoryData } from './Inventory'
import { Facts, list, Records, type Review } from './Records'
import type { ScopeData } from './Scope'

interface MaintenanceData {
  source_revision: string
  test_revision: string
  gaps: string[]
  proposals: {
    case_id: string
    revision: number
    variant_id: string
    check_ids: string[]
    suite_id: string
    operation_ids: string[]
    obligation_ids: string[]
    method: string
    fixtures: string[]
    related_cases: string[]
    action: string
    scope: string
    reason: string
  }[]
}

export interface PlanData extends InventoryData {
  revision: string
  scope: ScopeData | null
  maintenance: MaintenanceData | null
}

type Open = (view: 'answers' | 'scope' | 'surfaces' | 'operations' | 'methods', id: string, revision?: string) => void

export function Maintenance({ data, open, review, navigate }: {
  data: MaintenanceData | null; open: Open; review: Review; navigate: Navigate
}) {
  if (!data) return <p className="notice">No maintenance proposals saved at this revision.</p>
  const revision = data.test_revision
  return (
    <section className="stack">
      <div>
        <h2>Proposed changes</h2>
        <p className="muted">Review the affected records before making changes. See Workflow for run notes.</p>
      </div>
      <Facts values={{ Source: <code>{data.source_revision}</code>, Tests: <code>{revision}</code> }} />
      <Records name="Proposals" rows={data.proposals} review={review}
        id={row => [row.case_id, row.revision, row.variant_id, ...row.check_ids, row.action, row.reason].join('/')}
        title={row => row.action} summary={row => row.reason}
        category={row => row.suite_id || 'Product'} groupLabel="suites"
        details={row => <Facts values={{
          'Review scope': row.scope, Reason: row.reason,
          Case: row.case_id ? <button className="link"
            onClick={() => navigate('suites', {
              case_id: row.case_id, revision, ...(row.variant_id && { variant: row.variant_id }),
            })}>{row.case_id} · r{row.revision}</button> : 'Area-wide review',
          Variant: row.variant_id || 'No specific variant', Checks: list(row.check_ids),
          Operations: <References ids={row.operation_ids} open={id => open('operations', id, revision)} />,
          Obligations: <References ids={row.obligation_ids} open={id => open('scope', id, revision)} />,
          Method: row.method && <button className="link" onClick={() => open('methods', row.method)}>{row.method}</button>,
          Fixtures: list(row.fixtures),
          'Related cases': <References ids={row.related_cases} open={case_id => navigate('suites', { case_id, revision })} />,
        }} />} />
    </section>
  )
}

/** Show missing records separately from explicit decisions and from runtime evidence. */
export function Gaps({ data, tree, open, openCase, openProcedure, reviewLinks }: {
  data: PlanData; tree?: Tree; open: Open; openCase: (id: string, variant?: string) => void
  openProcedure: (id: string) => void; reviewLinks: (id: string) => void
}) {
  const { inventory, assessment, existing, scope, maintenance } = data
  const examined = new Set(assessment?.operations.flatMap(item => item.surface_ids))
  const decided = new Set(scope?.obligations.map(item => item.operation_id))
  const referenced = new Set(tree?.cases.flatMap(item => item.obligation_ids ?? []))
  const verified = new Set(Object.values(tree?.verified_obligations ?? {}).flat())
  const linkIssues = Object.entries(tree?.link_issues ?? {})
  const unlinked = tree?.cases.concat(tree.journeys ?? []).flatMap(record => {
    const procedure = record.id.startsWith('journey.') ? tree.journey_sources?.[record.id] : undefined
    return implementation(record, tree).variants
      .filter(variant => variant.missing.length)
      .map(variant => ({ record, variant, procedure }))
  }) ?? []
  const pending = assessment?.answers.filter(row => row.unresolved || row.status === 'unknown' || row.status === 'conflicting') ?? []
  const procedures = Object.entries(tree?.diagnostics ?? {})
    .filter(([id, issues]) => id.startsWith('journey.') && issues.length)
  const procedureMessages = new Set(procedures.flatMap(([, issues]) => issues.map(issue => issue.message)))
  const references = [
    { name: 'Interfaces without a recorded behavior', open: (id: string) => open('surfaces', id),
      ids: inventory?.surfaces.map(item => item.id).filter(id => !examined.has(id)) ?? [] },
    { name: 'Operations without a scope decision', open: (id: string) => open('operations', id),
      ids: assessment?.operations.map(item => item.id).filter(id => !decided.has(id)) ?? [] },
    { name: 'Scope decisions needed', open: (id: string) => open('scope', id),
      ids: scope?.obligations.filter(item => item.decision === 'needs_decision').map(item => item.id) ?? [] },
    { name: 'Required behaviors without a case', open: (id: string) => open('scope', id),
      ids: tree ? scope?.required_obligations.filter(id => !referenced.has(id)) ?? [] : [] },
    { name: 'Required behaviors with unverified check links', open: (id: string) => open('scope', id),
      ids: scope?.required_obligations.filter(id => referenced.has(id) && !verified.has(id)) ?? [] },
    { name: 'Cases with unresolved specifications', open: openCase,
      ids: tree?.cases.filter(item => tree.diagnostics[item.id]?.length).map(item => item.id) ?? [] },
  ].filter(section => section.ids.length > 0)
  const notes: [string, string[] | undefined][] = [
    ['Source inspection', inventory?.gaps.map(item => item.path + ' · ' + item.reason)],
    ['Product assessment', assessment?.gaps],
    ['Existing tests', existing?.gaps],
    ['Scope and budget', scope?.gaps],
    ['Test repository', tree?.issues?.filter(issue => !procedureMessages.has(issue))],
    ['Maintenance', maintenance?.gaps],
  ]

  return (
    <section className="stack">
      <div>
        <h2>Open questions and missing evidence</h2>
        <p className="muted">These gaps apply to the saved plan. Check Runs for execution evidence.</p>
      </div>
      {(!assessment || !scope || !tree) && (
        <p className="notice">The comparison is partial. Missing records include {[
          !assessment && 'product assessment', !scope && 'scope', !tree && 'case inventory',
        ].filter(Boolean).join(', ')}.</p>
      )}
      {existing && existing.access !== 'source' && <p className="notice">Existing test access · {existing.access}</p>}
      {pending.length > 0 && <div>
        <h3>Unresolved answers · {pending.length}</h3>
        <ul>
          {pending.map(item => (
            <li key={answerId(item)}>
              <button className="link" onClick={() => open('answers', answerId(item))}>
                {item.question_id} · {item.subject}
              </button> — {item.status} · {item.unresolved || item.answer}
            </li>
          ))}
        </ul>
      </div>}
      {references.map(group => (
        <div key={group.name}>
          <h3>{group.name} · {group.ids.length}</h3>
          <References ids={group.ids} open={group.open} />
        </div>
      ))}
      {linkIssues.length > 0 && <div>
        <h3>Case links to review · {linkIssues.length}</h3>
        <ul>
          {linkIssues.map(([id, reason]) => <li key={id}>
            <button className="link" onClick={() => reviewLinks(id)}>{id}</button> — {reason}
          </li>)}
        </ul>
      </div>}
      {procedures.length > 0 && <div>
        <h3>Procedures that cannot run · {procedures.length}</h3>
        <ul>
          {procedures.map(([id, issues]) => {
            // A long execution ID can be a hash. Only the snapshot identifies its source.
            const procedure = tree?.journey_sources?.[id]
            return <li key={id}>
              {procedure && <button className="link" onClick={() => openProcedure(procedure)}>{procedure}</button>}
              {issues.map((issue, index) => <p key={index}>{issue.message}</p>)}
            </li>
          })}
        </ul>
      </div>}
      {unlinked.length > 0 && (
        <details className="plan-inputs">
          <summary>Variants with unlinked automated checks · {unlinked.length}</summary>
          <ul>
            {unlinked.map(({ record, variant, procedure }) => (
              <li key={record.id + '/' + variant.id}>
                <button className="link" onClick={() => procedure ? openProcedure(procedure) : openCase(record.id, variant.id)}>
                  {procedure ? 'Procedure · ' + procedure : record.id} · r{record.revision} · {variant.id}
                </button> — {list(variant.missing.map(check => check.id))}
              </li>
            ))}
          </ul>
        </details>
      )}
      {notes.map(([name, items]) => items?.length ? (
        <details key={name} className="plan-inputs">
          <summary>{name} · {items.length}</summary>
          <ul>{items.map((note, index) => <li key={index}>{note}</li>)}</ul>
        </details>
      ) : null)}
      {!pending.length && !references.length && !linkIssues.length && !procedures.length && !unlinked.length
        && !notes.some(([, items]) => items?.length)
        && <p>No additional gaps recorded.</p>}
    </section>
  )
}
