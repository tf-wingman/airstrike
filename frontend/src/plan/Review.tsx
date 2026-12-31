import { Search } from 'lucide-react'
import { useMemo, useState } from 'react'
import { pageRows, Paging } from '../Paging'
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
      <Records name="Proposals" rows={data.proposals} review={review} empty="This review proposed no changes."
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

interface Gap {
  label?: string
  detail: string
  open?: () => void
}

interface Group {
  name: string
  rows: Gap[]
  collapsed?: boolean
}

function GapGroup({ group, searching }: { group: Group, searching: boolean }) {
  const [page, setPage] = useState(0)
  const range = pageRows(group.rows, page)
  const title = group.name + ' · ' + range.total
  const body = <>
    <Paging label={group.name} page={range} onChange={setPage}/>
    <ul>
      {range.rows.map(({ label, detail, open }, index) => <li key={range.start + index}>
        {open && <button className="link" onClick={open}>{label}</button>}
        {open && detail && ' — '}<span>{detail}</span>
      </li>)}
    </ul>
  </>
  if (!searching && (group.collapsed || range.last > 0)) {
    return <details className="plan-inputs"><summary>{title}</summary>{body}</details>
  }
  return <div><h3>{title}</h3>{body}</div>
}

/** Show missing records separately from explicit decisions and from runtime evidence. */
export function Gaps({ data, tree, open, openCase, openProcedure, reviewLinks, onSearch }: {
  data: PlanData; tree?: Tree; open: Open; openCase: (id: string, variant?: string) => void
  openProcedure: (id: string) => void; reviewLinks: (id: string) => void; onSearch?: (search: string) => void
}) {
  const [search, setSearch] = useState('')
  const { inventory, assessment, existing, scope, maintenance } = data
  const examined = new Set(assessment?.operations.flatMap(item => item.surface_ids))
  const decided = new Set(scope?.obligations.map(item => item.operation_id))
  const referenced = new Set(tree?.cases.flatMap(item => item.obligation_ids ?? []))
  const verified = new Set(Object.values(tree?.verified_obligations ?? {}).flat())
  const linkIssues = Object.entries(tree?.link_issues ?? {})
  const unlinked = useMemo(() => tree?.cases.concat(tree.journeys ?? []).flatMap(record => {
    const procedure = record.id.startsWith('journey.') ? tree.journey_sources?.[record.id] : undefined
    return implementation(record, tree).variants
      .filter(variant => variant.missing.length)
      .map(variant => ({ record, variant, procedure }))
  }) ?? [], [tree])
  const pending = assessment?.answers.filter(row => row.unresolved || row.status === 'unknown' || row.status === 'conflicting') ?? []
  const procedures = Object.entries(tree?.diagnostics ?? {})
    .filter(([id, issues]) => id.startsWith('journey.') && issues.length)
  const procedureMessages = new Set(procedures.flatMap(([, issues]) => issues.map(issue => issue.message)))
  const obligations = new Map(scope?.obligations.map(row => [row.id, row]))
  function obligation(id: string): Gap {
    const row = obligations.get(id)
    return {
      label: id, detail: [row?.suite, row?.event, row?.variant].filter(Boolean).join(' · '),
      open: () => open('scope', id),
    }
  }
  const notes: [string, string[] | undefined][] = [
    ['Source inspection', inventory?.gaps.map(item => item.path + ' · ' + item.reason)],
    ['Product assessment', assessment?.gaps],
    ['Existing tests', existing?.gaps],
    ['Scope and budget', scope?.gaps],
    ['Test repository', tree?.issues?.filter(issue => !procedureMessages.has(issue))],
    ['Maintenance', maintenance?.gaps],
  ]

  const groups: Group[] = [
    { name: 'Unresolved answers', rows: pending.map(item => ({
      label: item.question_id + ' · ' + item.subject,
      detail: item.status + ' · ' + (item.unresolved || item.answer),
      open: () => open('answers', answerId(item)),
    })) },
    { name: 'Interfaces without a recorded behavior',
      rows: inventory?.surfaces.filter(row => !examined.has(row.id)).map(row => ({
        label: row.id, detail: row.name + ' · ' + row.path, open: () => open('surfaces', row.id),
      })) ?? [] },
    { name: 'Operations without a scope decision',
      rows: assessment?.operations.filter(row => !decided.has(row.id)).map(row => ({
        label: row.id, detail: row.title, open: () => open('operations', row.id),
      })) ?? [] },
    { name: 'Scope decisions needed',
      rows: scope?.obligations.filter(row => row.decision === 'needs_decision').map(row => obligation(row.id)) ?? [] },
    { name: 'Required behaviors without a case',
      rows: tree ? scope?.required_obligations.filter(id => !referenced.has(id)).map(obligation) ?? [] : [] },
    { name: 'Required behaviors with unverified check links',
      rows: scope?.required_obligations.filter(id => referenced.has(id) && !verified.has(id)).map(obligation) ?? [] },
    { name: 'Cases with unresolved specifications',
      rows: tree?.cases.filter(row => tree.diagnostics[row.id]?.length).map(row => ({
        label: row.id, detail: row.title, open: () => openCase(row.id),
      })) ?? [] },
    { name: 'Case links to review', rows: linkIssues.map(([id, reason]) => ({
      label: id, detail: reason, open: () => reviewLinks(id),
    })) },
    { name: 'Procedures that cannot run', rows: procedures.map(([id, issues]) => {
      // Long execution IDs can be hashes. Use the source from this snapshot.
      const procedure = tree?.journey_sources?.[id]
      return {
        label: procedure, detail: issues.map(issue => issue.message).join(' '),
        open: procedure ? () => openProcedure(procedure) : undefined,
      }
    }) },
    { name: 'Variants with unlinked automated checks', collapsed: true,
      rows: unlinked.map(({ record, variant, procedure }) => ({
        label: [procedure ? 'Procedure · ' + procedure : record.id, 'r' + record.revision, variant.id].join(' · '),
        detail: list(variant.missing.map(check => check.id)),
        open: () => procedure ? openProcedure(procedure) : openCase(record.id, variant.id),
      })) },
    ...notes.map(([name, items]) => ({ name, collapsed: true, rows: (items ?? []).map(detail => ({ detail })) })),
  ]
  const query = search.trim().toLowerCase()
  const total = groups.reduce((sum, group) => sum + group.rows.length, 0)
  const matches = groups.map(group => !query || group.name.toLowerCase().includes(query) ? group : {
    ...group, rows: group.rows.filter(row => [row.label, row.detail].join(' ').toLowerCase().includes(query)),
  }).filter(group => group.rows.length)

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
      {total > 0 && <div className="plan-search">
        <label>
          <Search aria-hidden />
          <input type="search" aria-label="Search gaps" placeholder="Search gaps" value={search}
            onChange={event => { setSearch(event.target.value); onSearch?.(event.target.value) }}/>
        </label>
        <span role="status" className="muted">
          {query && matches.reduce((sum, group) => sum + group.rows.length, 0) + ' of '}{total} {total === 1 ? 'entry' : 'entries'}
        </span>
      </div>}
      {matches.map(group => <GapGroup key={group.name + '/' + query} group={group} searching={!!query}/>)}
      {!matches.length && <p>{total ? 'No matching gaps.' : 'No additional gaps recorded.'}</p>}
    </section>
  )
}
