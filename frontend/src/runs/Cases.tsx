import { useMemo, useState } from 'react'
import type { Binding, CaseRecord, RunProfile, Suite } from '../suites/records'
import './cases.css'

export type Choice = Pick<Binding, 'case_id' | 'variant_id'>
export interface Tree {
  revision: string
  suites: Pick<Suite, 'id' | 'title' | 'case_ids'>[]
  cases: Pick<CaseRecord, 'id' | 'title' | 'revision' | 'suite_id' | 'variants' | 'steps'>[]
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

export function choices(tree: Tree, targets: string[] = []) {
  const profiles = new Map(tree.profiles.map(profile => [profile.id, profile]))
  const runners = new Map<string, Set<string>>()
  for (const binding of tree.bindings) {
    const key = choiceId(binding) + '@' + binding.revision
    const profile = profiles.get(binding.profile_id)
    const names = runners.get(key) ?? new Set<string>()
    if (!profile) names.add('Missing profile')
    else if (!targets.length || !profile.targets?.length || profile.targets.some(id => targets.includes(id))) {
      names.add(runnerName(profile.runner))
    }
    runners.set(key, names)
  }
  return tree.cases.flatMap(record => {
    const manual = record.steps?.some(step => step.checks?.some(check => check.manual_by))
    return (record.variants ?? []).map(variant => {
      const choice = { case_id: record.id, variant_id: variant.id }
      const id = choiceId(choice)
      const bindings = runners.get(id + '@' + record.revision)
      const names = [...(bindings ?? [])]
      if (bindings && !names.length) names.push('No matching target')
      if (manual) names.push('Manual')
      if (!names.length) names.push('No binding')
      return {
        id, choice, title: record.title, revision: record.revision, suite: record.suite_id,
        accepted: tree.accepted[record.id] === record.revision,
        runners: names,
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

export function Cases({ tree, rows, selected, onChange, onFilters }: Props) {
  const [filters, setFilters] = useState({ search: '', suite: '', runner: '', selection: '' })
  const selectedIds = new Set(selected.map(choiceId))
  const members = useMemo(() => new Set(tree.suites.find(suite => suite.id === filters.suite)?.case_ids), [tree.suites, filters.suite])
  const search = filters.search.toLowerCase().trim()
  const visible = rows.filter(row =>
    (!search || (row.id + ' ' + row.title).toLowerCase().includes(search)) &&
    (!filters.suite || filters.suite === row.suite || members.has(row.choice.case_id)) &&
    (!filters.runner || row.runners.includes(filters.runner)) &&
    (!filters.selection || selectedIds.has(row.id)),
  )
  const runners = [...new Set([...rows.flatMap(row => row.runners), filters.runner].filter(Boolean))].sort()
  const all = visible.length > 0 && visible.every(row => selectedIds.has(row.id))

  function filter(key: keyof typeof filters, value: string) {
    const next = { ...filters, [key]: value }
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
      <h2>Cases and variants</h2>
      <span className="muted">{selected.length} of {rows.length} variants selected</span>
    </div>
    <div className="run-filters">
      <input aria-label="Find a case or variant" type="search" value={filters.search} placeholder="Find a case or variant"
        onKeyDown={event => { if (event.key === 'Enter') event.preventDefault() }}
        onChange={event => filter('search', event.target.value)} />
      <select aria-label="Suite" value={filters.suite} onChange={event => filter('suite', event.target.value)}>
        <option value="">All suites</option>
        {tree.suites.map(suite => <option key={suite.id} value={suite.id}>{suite.title}</option>)}
      </select>
      <select aria-label="Runner" value={filters.runner} onChange={event => filter('runner', event.target.value)}>
        <option value="">All runners</option>
        {runners.map(runner => <option key={runner}>{runner}</option>)}
      </select>
      <label className="row"><input type="checkbox" checked={!!filters.selection}
        onChange={event => filter('selection', event.target.checked ? 'selected' : '')} />Selected only</label>
    </div>
    {visible.length === 0 ? <p className="notice">No variants match these filters.</p> :
      <div className="table-wrap run-choice-table">
        <table>
          <thead><tr>
            <th scope="col"><label className="row">
              <input type="checkbox" aria-label={'Select all ' + visible.length + ' visible variants'} checked={all}
                ref={node => { if (node) node.indeterminate = !all && visible.some(row => selectedIds.has(row.id)) }}
                onChange={event => toggle(visible, event.target.checked)} />
              Case · {visible.length} visible {visible.length === 1 ? 'variant' : 'variants'}
            </label></th>
            <th scope="col">Variant</th>
            <th scope="col">Runner</th>
            <th scope="col">Design</th>
          </tr></thead>
          <tbody>
            {visible.map(row => <tr key={row.id} className={selectedIds.has(row.id) ? 'selected' : ''}>
              <td><label>
                <input type="checkbox" aria-label={row.id} checked={selectedIds.has(row.id)}
                  onChange={event => toggle([row], event.target.checked)} />
                <span>{row.title}<small>{row.choice.case_id} · r{row.revision}</small></span>
              </label></td>
              <td><code>{row.choice.variant_id}</code></td>
              <td>{row.runners.join(' · ')}</td>
              <td>{row.accepted ? 'Accepted' : 'Draft'}</td>
            </tr>)}
          </tbody>
        </table>
      </div>}
  </div>
}
