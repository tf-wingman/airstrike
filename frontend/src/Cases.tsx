import { useState } from 'react'
import { ChevronRight, ChevronDown, Play, Search, Folder, Plus, ListFilter, RotateCcw } from 'lucide-react'
import { assignments, count, enabled, latest, verdict, type Workspace, type Test } from './api'
import { Badge, Technique, Spec } from './ui'

type Props = {
  data: Workspace
  plan: (keys: string[]) => void
  showRun: (id: string) => void
  configure: (kind: 'method' | 'case', keys: string[], enabled: boolean) => void
  busy: boolean
  add: () => void
  revise: (test: Test) => void
}

export function Cases({ data, plan, showRun, configure, busy, add, revise }: Props) {
  const [query, search] = useState('')
  const [method, filter] = useState('')
  const [selected, select] = useState<string[]>([])
  const [collapsed, fold] = useState<string[]>([])
  const [expanded, expand] = useState('')
  const active = data.cases.filter((c) => c.active)
  const visible = active.filter(
    (c) =>
      (!method || c.method === method) &&
      (c.name + ' ' + c.category).toLowerCase().includes(query.trim().toLowerCase()),
  )
  const runnable = visible.filter((t) => enabled(data, t)).map((t) => t.key)
  const chosen = runnable.filter((k) => selected.includes(k))
  const live = data.runs.find((r) => !r.finishedAt)
  const all = !!runnable.length && runnable.length === chosen.length
  const toggle = (arr: string[], key: string) =>
    arr.includes(key) ? arr.filter((k) => k !== key) : [...arr, key]
  const techniques = Object.fromEntries(data.methods.map((m) => [m.key, m]))
  function testRow(test: Test) {
    const { key, name } = test
    const open = expanded === key
    const on = enabled(data, test)
    const run = latest(data, test)
    const results = run?.results.filter((r) => r.key === key) ?? []
    return (
      <div className={'entry' + (open ? ' open' : '')} key={key}>
        <div className="case-row">
          <input
            type="checkbox"
            aria-label={'Select ' + name}
            disabled={!on}
            checked={chosen.includes(key)}
            onChange={() => select(toggle(selected, key))}
          />
          <button className="case-grid" aria-expanded={open} onClick={() => expand(open ? '' : key)}>
            <span className="case-name">{name}</span>
            <Technique method={techniques[test.method]} />
            <Badge status={on ? verdict(results) : 'disabled'} />
            <ChevronRight className="chevron" size={16} />
          </button>
        </div>
        {open && (
          <div className="inset">
            <table className="mapping">
              <thead>
                <tr>
                  <th>Host</th>
                  <th>Resource</th>
                </tr>
              </thead>
              <tbody>
                {assignments(data, [test])
                  .filter((a) => a.tests.length)
                  .map((a) => (
                    <tr key={a.key}>
                      <td>{a.host.name}</td>
                      <td>
                        {a.resource.name}
                        {a.disabled ? ' · Disabled' : ''}
                        <small>{a.resource.detail}</small>
                      </td>
                    </tr>
                  ))}
              </tbody>
            </table>
            <Spec test={test} />
            <div className="actions">
              {on ? (
                <button disabled={!!live} className="secondary" onClick={() => plan([key])}>
                  <Play />
                  Run case
                </button>
              ) : !test.hosts.length ? (
                <span>Enable a resource under {data.name} hosts.</span>
              ) : (
                <button
                  className="secondary"
                  disabled={busy}
                  onClick={() => configure('method', [test.method], true)}
                >
                  Enable {techniques[test.method].name}
                </button>
              )}
              {test.program && (
                <button className="link" onClick={() => revise(test)}>
                  Revise with assistant
                </button>
              )}
              {run && (
                <button className="link" onClick={() => showRun(run.id)}>
                  View last run
                </button>
              )}
              <button
                className="muted-link"
                disabled={busy}
                onClick={() => {
                  select(selected.filter((k) => k !== key))
                  configure('case', [key], false)
                }}
              >
                Archive case
              </button>
            </div>
          </div>
        )}
      </div>
    )
  }
  return (
    <>
      <div className="line heading">
        <h1>
          Test cases <span>{active.length}</span>
        </h1>
        {live ? (
          <button className="primary" onClick={() => showRun(live.id)}>
            View active run
          </button>
        ) : (
          <button
            className="primary"
            disabled={!runnable.length}
            onClick={() => plan(chosen.length ? chosen : runnable)}
          >
            <Play size={15} fill="currentColor" />
            {chosen.length ? 'Run selected (' + chosen.length + ')' : 'Run tests'}
          </button>
        )}
      </div>
      <div className="toolbar">
        <label className="search">
          <Search size={16} />
          <input
            type="search"
            placeholder="Search cases"
            aria-label="Search cases"
            value={query}
            onChange={(e) => {
              search(e.target.value)
              select([])
              fold([])
            }}
          />
        </label>
        <label className="filter">
          <ListFilter size={16} />
          <span>{techniques[method]?.name ?? 'All methods'}</span>
          <ChevronDown size={14} />
          <select
            aria-label="Filter by method"
            value={method}
            onChange={(e) => {
              filter(e.target.value)
              select([])
              fold([])
            }}
          >
            <option value="">All methods</option>
            {data.methods.map((m) => (
              <option key={m.key} value={m.key}>
                {m.name}
              </option>
            ))}
          </select>
        </label>
        <button className="secondary add" onClick={add}>
          <Plus />
          Add cases
        </button>
      </div>
      <div className="table">
        <div className="case-row columns">
          <input
            aria-label="Select all runnable cases"
            type="checkbox"
            checked={all}
            ref={(el) => {
              if (el) el.indeterminate = !!chosen.length && !all
            }}
            disabled={!runnable.length}
            onChange={() => select(all ? [] : runnable)}
          />
          <div className="case-grid">
            <span>Test case</span>
            <span className="method-col">Method</span>
            <span>Last result</span>
          </div>
        </div>
        {[...new Set(visible.map((c) => c.category))].map((title) => {
          const group = visible.filter((c) => c.category === title)
          const hidden = collapsed.includes(title)
          return (
            <section key={title}>
              <button
                className="group"
                aria-expanded={!hidden}
                onClick={() => fold(toggle(collapsed, title))}
              >
                <ChevronRight size={15} className="chevron" />
                <Folder size={16} />
                {title}
                <span>{group.length}</span>
              </button>
              {!hidden && group.map(testRow)}
            </section>
          )
        })}
        {!visible.length && (
          <div className="empty">
            {active.length ? 'No matching cases' : 'No active cases'}
            {active.length > 0 && (
              <button
                className="link"
                onClick={() => {
                  search('')
                  filter('')
                  select([])
                }}
              >
                <RotateCcw />
                Clear filters
              </button>
            )}
          </div>
        )}
      </div>
    </>
  )
}

export function Methods({ data, configure, busy }: Pick<Props, 'data' | 'configure' | 'busy'>) {
  return (
    <>
      <div className="line heading">
        <h1>
          Testing methods <span>{data.methods.length}</span>
        </h1>
      </div>
      <div className="methods">
        {data.methods.map((m) => {
          const cases = data.cases.filter((c) => c.active && c.method === m.key)
          return (
            <div key={m.key} className="method">
              <div>
                <Technique method={m} />
                <p>{m.description}</p>
                <details>
                  <summary>{count(cases.length, 'case')}</summary>
                  <ul>
                    {cases.map((c) => (
                      <li key={c.key}>{c.name}</li>
                    ))}
                  </ul>
                </details>
              </div>
              <button
                role="switch"
                aria-label={m.name}
                aria-checked={m.enabled}
                disabled={busy}
                onClick={() => configure('method', [m.key], !m.enabled)}
              >
                <span />
              </button>
            </div>
          )
        })}
      </div>
    </>
  )
}
