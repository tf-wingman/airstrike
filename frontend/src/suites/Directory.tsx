import { useEffect, useState, type ReactNode } from 'react'
import { Check, FilePenLine, FolderOpen, Plus, Search } from 'lucide-react'
import { pageRows, Paging } from '../Paging'
import type { PageProps, Params } from '../types'
import type { CaseRecord, Suite, Tree } from './records'
import { isAccepted, suiteCases } from './records'
import { locationOf, names } from './Editor'
import type { Kind } from './draft'
import { Facts, methodName } from './Sheet'

export interface BrowseProps extends Pick<PageProps, 'navigate' | 'setContext' | 'params'> {
  tree: Tree
}

export function ReviewState({ accepted }: { accepted: boolean }) {
  return <span className="row syntax-constant">{accepted ? <><Check color="var(--pass)"/>Accepted</> : <><FilePenLine/>Draft</>}</span>
}

function Listing<T extends { id: string, title: string }>({ label, records, search, setSearch, children }: {
  label: Kind, records: T[], search: string, setSearch: (text: string) => void, children: (rows: T[]) => ReactNode
}) {
  const [page, setPage] = useState(0)
  const query = search.trim().toLowerCase()
  const matches = query ? records.filter(item => (item.title + ' ' + item.id).toLowerCase().includes(query)) : records
  const range = pageRows(matches, page)
  return <>
    <div className="row">
      <label className="suite-search">
        <Search/><input type="search" value={search} aria-label="Find by title or ID" placeholder="Find by title or ID"
          onChange={event => { setPage(0); setSearch(event.target.value) }}/>
      </label>
      <Paging label={label} page={range} onChange={setPage}/>
    </div>
    {matches.length ? <div className="table-wrap" key={range.index + '/' + query}>{children(range.rows)}</div>
      : <p>No matching {label}.</p>}
  </>
}

function Cases({ records, tree, open, suite }: {
  records: CaseRecord[], tree: Tree, open: (params: Params) => void, suite?: string
}) {
  return <table aria-label="Cases">
    <thead><tr><th>Case</th><th>Revision</th><th>Review</th><th>Method</th><th>Variants</th></tr></thead>
    <tbody>{records.map(record => <tr key={record.id}>
      <th scope="row">
        <button className="link" onClick={() => open({ case_id: record.id, suite: suite || record.suite_id })}>
          {record.title}
        </button>
        <div className="muted mono">{record.id}</div>
      </th>
      <td className="syntax-number">{record.revision}</td>
      <td><ReviewState accepted={isAccepted(record, tree)}/></td>
      <td className="syntax-type">{record.method ? methodName(record.method) : 'Undecided'}</td>
      <td className="syntax-number">{record.variants?.length ?? 0}</td>
    </tr>)}</tbody>
  </table>
}

export function SuiteSheet({ suite, tree, navigate, search, setSearch }: Pick<BrowseProps, 'tree' | 'navigate'> & {
  suite: Suite, search: string, setSearch: (search: string) => void
}) {
  const records = suiteCases(suite, tree.cases)
  const missing = suite.case_ids.filter(id => !records.some(c => c.id === id))
  return <div className="suite-sheet">
    <section className="stack">
      <h2>Purpose</h2>
      <p className="suite-intent">{suite.purpose}</p>
      <Facts rows={[['Boundary', suite.boundary], ['Shared setup', suite.setup]]}/>
    </section>
    <section className="stack">
      <div className="row suite-row-title">
        <h2>Cases · {records.length}</h2>
        {tree.revision === tree.head && <button className="primary" onClick={() =>
          navigate('suites', { action: 'new', view: 'cases', suite: suite.id, revision: tree.revision })}><Plus/>New case</button>}
      </div>
      {missing.length > 0 && <p className="notice">Unavailable cases · {missing.join(', ')}</p>}
      {records.length === 0 ? <p>No cases in this suite.</p> :
        <Listing label="cases" records={records} {...{ search, setSearch }}>
          {rows => <Cases records={rows} tree={tree} suite={suite.id}
            open={params => navigate('suites', { ...params, revision: tree.revision })}/>}
        </Listing>}
    </section>
  </div>
}

export function Directory({ tree, params, navigate, setContext }: BrowseProps) {
  const [search, setSearch] = useState('')
  const view: Kind = params.view === 'cases' || params.view === 'procedures' ? params.view : 'suites'
  const canCreate = view === 'suites' || (view === 'cases' ? tree.suites.length > 0 : tree.cases.length > 0)
  const open = (next: Params) => navigate('suites', { ...next, revision: tree.revision })
  const total = tree.cases.length

  useEffect(() => {
    setContext({ revision: tree.revision, filters: { view, search } })
  }, [tree.revision, search, view, setContext])

  return <>
    <header className="page-header">
      <div>
        <h1>Suites</h1>
        <p className="muted">{total} distinct {total === 1 ? 'case' : 'cases'}. Shared cases count once.</p>
      </div>
      {tree.revision === tree.head && canCreate && <button className="primary" onClick={() => open({ action: 'new', view })}>
        <Plus/>New {names[view]}
      </button>}
    </header>
    <nav className="tabs" aria-label="Browse designs">
      {([['suites', 'By task'], ['cases', 'All cases'], ['procedures', 'Procedures']] as const).map(([key, label]) =>
        <button aria-current={view === key ? 'page' : undefined} key={key} onClick={() => {
          setSearch('')
          open({ view: key })
        }}>{label}</button>)}
    </nav>
    {!tree[view].length ? <div className="empty">
      <FolderOpen size={30}/>
      <h2>No {view} yet</h2>
      {view === 'suites' && <>
        <p>Start a suite for a user task or open the plan to design cases from product evidence.</p>
        <button onClick={() => navigate('plan')}>Open plan</button>
      </>}
      {view === 'cases' && <p>{canCreate ? 'Write a shared procedure and its variants.' : 'Create a suite first.'}</p>}
      {view === 'procedures' && <p>{canCreate ? 'Join steps from one or more cases into a user journey.' : 'Add cases before joining their steps.'}</p>}
    </div> : <div className="stack">
      {view === 'cases' && <Listing label="cases" records={tree.cases} {...{ search, setSearch }}>
        {rows => <Cases records={rows} tree={tree} open={open}/>}
      </Listing>}
      {view === 'suites' && <Listing label="suites" records={tree.suites} {...{ search, setSearch }}>
        {suites => <table aria-label="Suites by task">
          <thead><tr><th>Suite</th><th>Purpose</th><th>Cases</th><th>Drafts</th></tr></thead>
          <tbody>{suites.map(suite => {
            const records = suiteCases(suite, tree.cases)
            return <tr key={suite.id}>
              <th scope="row">
                <button className="link" onClick={() => open(locationOf(suite))}>{suite.title}</button>
                <div className="mono muted">{suite.id}</div>
              </th>
              <td>{suite.purpose}</td>
              <td className="syntax-number">{records.length}</td>
              <td className="syntax-number">{records.filter(c => !isAccepted(c, tree)).length}</td>
            </tr>
          })}</tbody>
        </table>}
      </Listing>}
      {view === 'procedures' && <Listing label="procedures" records={tree.procedures} {...{ search, setSearch }}>
        {journeys => <table aria-label="Procedures">
          <thead><tr><th>Procedure</th><th>Starting interface</th><th>Final result</th><th>Steps</th></tr></thead>
          <tbody>{journeys.map(item => <tr key={item.id}>
            <th scope="row">
              <button className="link" onClick={() => open(locationOf(item))}>{item.title}</button>
              <div className="mono muted">{item.id}</div>
            </th>
            <td className="syntax-type">{item.interface}</td><td>{item.outcome}</td>
            <td className="syntax-number">{item.steps.length}</td>
          </tr>)}</tbody>
        </table>}
      </Listing>}
    </div>}
  </>
}
