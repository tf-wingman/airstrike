import { useMemo, useState } from 'react'
import type { Binding, CaseRecord, RunProfile, Suite } from '../suites/records'
import type { Target } from '../types'
import { count } from './campaign'
import { pageOf, pageRows, Paging } from '../Paging'
import './cases.css'

export type Choice = Pick<Binding, 'case_id' | 'variant_id'>
type RecordFields = Pick<CaseRecord, 'id' | 'title' | 'revision' | 'suite_id' | 'variants' | 'steps'>
export interface Tree {
  revision: string
  suites: Pick<Suite, 'id' | 'title' | 'case_ids'>[]
  cases: RecordFields[]
  journeys?: RecordFields[]
  journey_sources?: Record<string, string>
  bindings: Pick<Binding, 'case_id' | 'variant_id' | 'revision' | 'profile_id'>[]
  profiles: Pick<RunProfile, 'id' | 'runner' | 'targets'>[]
  accepted: Record<string, number>
}

export function choiceId(choice: Choice) {
  return choice.case_id + '/' + choice.variant_id
}

export function runnerName(name: string) {
  switch (name) {
    case 'cargo': return 'cargo test'
    case 'playwright': return 'Playwright Test'
    default: return name
  }
}

type Host = Pick<Target, 'id' | 'runners'>
type Profile = Tree['profiles'][number]

function runnerPreview(bindings: (Profile | undefined)[] | undefined, targets: Host[], manual: boolean) {
  const blocked: string[] = []
  if (!bindings) return { runners: [manual ? 'Manual' : 'No binding'], blocked }
  const names = new Set<string>()
  for (const target of targets) {
    const applicable = bindings.filter(profile => !profile?.targets?.length || profile.targets.includes(target.id))
    if (!applicable.length) continue
    const profile = applicable[0]
    if (applicable.length > 1) names.add('Ambiguous bindings')
    else if (!profile) names.add('Missing profile')
    else if (!target.runners.includes(profile.runner)) blocked.push(target.id)
    else {
      names.add(runnerName(profile.runner))
      if (manual) names.add('Manual')
    }
  }
  if (!names.size) names.add(blocked.length ? 'Runner unavailable' : 'No matching target')
  return { runners: [...names], blocked }
}

export function choices(tree: Tree, targets: Host[]) {
  const profiles = new Map(tree.profiles.map(profile => [profile.id, profile]))
  const bindings = new Map<string, (Profile | undefined)[]>()
  for (const binding of tree.bindings) {
    const key = choiceId(binding) + '@' + binding.revision
    const matches = bindings.get(key) ?? []
    matches.push(profiles.get(binding.profile_id))
    bindings.set(key, matches)
  }
  const journeys = new Set(tree.journeys)
  return [...tree.cases, ...journeys].flatMap(record => {
    const procedure = journeys.has(record)
    const manual = record.steps?.some(step => step.checks?.some(check => check.manual_by))
    return (record.variants ?? []).map(variant => {
      const choice = { case_id: record.id, variant_id: variant.id }
      const id = choiceId(choice)
      const matched = bindings.get(id + '@' + record.revision)
      return {
        id, choice, title: record.title, revision: record.revision,
        procedure, source: procedure ? tree.journey_sources?.[record.id] : undefined,
        accepted: !procedure && tree.accepted[record.id] === record.revision,
        ...runnerPreview(matched, targets, !!manual),
      }
    })
  })
}

interface Props {
  tree: Tree
  rows: ReturnType<typeof choices>
  selected: Choice[]
  onChange: (selected: Choice[]) => void
  onFilters?: (filters: Record<string, string>) => void
}

// A case belongs to its primary suite and can also appear in other suites.
// Count its variants once in each group, even if both records list the case.
function suiteChoices(tree: Tree) {
  const cases = new Map(tree.cases.map(record => [record.id, record]))
  const members = new Map(tree.suites.map(suite => [suite.id, new Set(suite.case_ids)]))
  for (const record of tree.cases) members.get(record.suite_id)?.add(record.id)
  return tree.suites.map(suite => {
    const variants = new Set<string>()
    for (const id of members.get(suite.id) ?? []) {
      for (const variant of cases.get(id)?.variants ?? []) variants.add(choiceId({ case_id: id, variant_id: variant.id }))
    }
    return { id: suite.id, title: suite.title, variants }
  }).sort((a, b) => a.title.localeCompare(b.title))
}

export function Cases({ tree, rows, selected, onChange, onFilters }: Props) {
  const [filters, setFilters] = useState({ search: '', suite: '', runner: '', selection: '', kind: '' })
  const hasProcedures = !!tree.journeys?.length
  const selectedIds = new Set(selected.map(choiceId))
  const [page, setPage] = useState(() => selected.length === 1 ? pageOf(rows.findIndex(row => selectedIds.has(row.id))) : 0)
  const availableCount = rows.filter(row => selectedIds.has(row.id)).length
  const suites = useMemo(() => suiteChoices(tree), [tree])
  const members = suites.find(suite => suite.id === filters.suite)?.variants
  const search = filters.search.toLowerCase().trim()
  const visible = rows.filter(row =>
    (!search || [row.id, row.title, row.source].join(' ').toLowerCase().includes(search)) &&
    (!filters.kind || row.procedure === (filters.kind === 'procedures')) &&
    (!filters.suite || members?.has(row.id)) &&
    (!filters.runner || row.runners.includes(filters.runner)) &&
    (!filters.selection || selectedIds.has(row.id)),
  )
  const runners = [...new Set([...rows.flatMap(row => row.runners), filters.runner].filter(Boolean))].sort()
  const range = pageRows(visible, page)
  const all = visible.length > 0 && visible.every(row => selectedIds.has(row.id))

  function filter(key: keyof typeof filters, value: string) {
    const next = { ...filters, [key]: value }
    if (next.kind === 'procedures') next.suite = ''
    setPage(0)
    setFilters(next)
    onFilters?.(next)
  }

  function toggle(items: typeof rows, checked: boolean) {
    const next = new Map(selected.map(item => [choiceId(item), item]))
    for (const { id, choice } of items) {
      if (checked) next.set(id, choice)
      else next.delete(id)
    }
    onChange([...next.values()])
  }

  if (!rows.length) return <p className="notice">No variants are available. Add a case with at least one variant in Suites.</p>
  return <div className="run-picker">
    <div className="row">
      <h2>{hasProcedures ? 'Case variants and procedures' : 'Cases and variants'}</h2>
      <span className="muted">{availableCount} of {count(rows.length, hasProcedures ? 'test' : 'variant')} selected</span>
    </div>
    {hasProcedures && <p className="muted">Each end-to-end procedure runs only its linked steps. Its source cases still need their own evidence.</p>}
    {runners.includes('Manual') && <p className="muted">After the run, select “Manual checks due” to record observations.</p>}
    <div className="run-filters">
      <input aria-label="Find a case, variant or procedure" type="search" value={filters.search} placeholder="Find a test"
        onKeyDown={event => { if (event.key === 'Enter') event.preventDefault() }}
        onChange={event => filter('search', event.target.value)} />
      {hasProcedures && <select aria-label="Test type" value={filters.kind} onChange={event => filter('kind', event.target.value)}>
        <option value="">All test types</option>
        <option value="cases">Case variants</option>
        <option value="procedures">End-to-end procedures</option>
      </select>}
      <select aria-label="Suite" disabled={filters.kind === 'procedures'} value={filters.suite} onChange={event => filter('suite', event.target.value)}>
        <option value="">All suites</option>
        {suites.map(({ id, title, variants }) => <option key={id} value={id}>
          {title} · {[...variants].filter(id => selectedIds.has(id)).length} of {count(variants.size, 'variant')} selected
        </option>)}
      </select>
      <select aria-label="Runner" value={filters.runner} onChange={event => filter('runner', event.target.value)}>
        <option value="">All runners</option>
        {runners.map(runner => <option key={runner}>{runner}</option>)}
      </select>
      <label className="row"><input type="checkbox" checked={!!filters.selection}
        onChange={event => filter('selection', event.target.checked ? 'selected' : '')} />Selected only</label>
    </div>
    <Paging label="tests" page={range} onChange={setPage} />
    {visible.length === 0 ? <p className="notice">No tests match these filters.</p> :
      <div className="table-wrap run-choice-table" key={range.index}>
        <table>
          <thead><tr>
            <th scope="col"><label className="row">
              <input type="checkbox" aria-label={'Select all ' + visible.length + (range.last ? ' matching' : ' visible') +
                (hasProcedures ? ' tests' : ' variants')} checked={all}
                ref={node => { if (node) node.indeterminate = !all && visible.some(row => selectedIds.has(row.id)) }}
                onChange={event => toggle(visible, event.target.checked)} />
              {range.last ? 'Select all ' + visible.length + ' matches' :
                (hasProcedures ? 'Test' : 'Case') + ' · ' + visible.length + ' visible'}
            </label></th>
            <th scope="col">Variant</th>
            <th scope="col">Runner</th>
            <th scope="col">Design</th>
          </tr></thead>
          <tbody>
            {range.rows.map(row => <tr key={row.id} className={selectedIds.has(row.id) ? 'selected' : ''}>
              <td><label>
                <input type="checkbox" aria-label={row.id} checked={selectedIds.has(row.id)}
                  onChange={event => toggle([row], event.target.checked)} />
                <span>{row.procedure && <strong>Procedure · </strong>}{row.title}
                  <small>{row.source || row.choice.case_id} · r{row.revision}</small>
                </span>
              </label></td>
              <td><code>{row.choice.variant_id}</code></td>
              <td><span className="syntax-string">{row.runners.join(' · ')}</span>
                {row.blocked.length > 0 && <small>Blocked on {row.blocked.join(', ')}</small>}
              </td>
              <td>{row.procedure ? 'Linked steps' : row.accepted ? 'Accepted' : 'Draft'}</td>
            </tr>)}
          </tbody>
        </table>
      </div>}
  </div>
}
