import { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { Box, ChevronDown, ClipboardList, History, Layers3, PanelRight, Play, Server, X } from 'lucide-react'
import { api, assignments, count, enabled, type Workspace, type Test, type Detail, type Action } from './api'
import { Cases, Methods } from './Cases'
import { Runs } from './Runs'
import { Assistant } from './Assistant'
import { Modal, Spec, Technique } from './ui'
import '@fontsource-variable/inter/index.css'
import './style.css'

const pages = [
  ['Test cases', ClipboardList],
  ['Test runs', History],
  ['Testing methods', Layers3],
] as const
type Page = (typeof pages)[number][0]
type Popup = Action | { kind: 'hosts'; keys: [] }
function App() {
  const [data, setData] = useState<Workspace>()
  const [page, go] = useState<Page>('Test cases')
  const [focus, focusResult] = useState<Detail>()
  const [compose, setCompose] = useState<{ prompt: string }>()
  const [current, openRun] = useState('')
  const [sidebar, show] = useState(() => window.innerWidth >= 1060)
  const [popup, setPopup] = useState<Popup>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const generation = useRef(0)
  const live = data?.runs.find((r) => !r.finishedAt)
  async function refresh() {
    const id = ++generation.current
    try {
      const next = await api<Workspace>('workspace')
      if (id === generation.current) setData(next)
    } catch (e) {
      setError((e as Error).message)
    }
  }
  useEffect(() => {
    refresh()
  }, [])
  useEffect(() => {
    if (!live) return
    const timer = setInterval(refresh, 1100)
    return () => clearInterval(timer)
  }, [live?.id])
  if (!data)
    return (
      <div className="empty">
        {error || 'Loading AirStrike…'}
        {error && (
          <button className="secondary" onClick={refresh}>
            Retry
          </button>
        )}
      </div>
    )

  function viewRun(id: string) {
    openRun(id)
    go('Test runs')
  }
  function review(action: Popup) {
    setError('')
    setPopup(action)
    if (window.innerWidth < 1060) show(false)
  }
  function author(test?: Test) {
    setPopup(undefined)
    focusResult(undefined)
    setCompose({ prompt: test ? 'Revise “' + test.name + '” to ' : 'Create a test case that ' })
    show(true)
  }
  const plan = (keys: string[]) => review({ kind: 'run', keys })
  async function change(operation: () => Promise<(() => void) | undefined>) {
    setBusy(true)
    setError('')
    try {
      const after = await operation()
      await refresh()
      if (popup?.kind !== 'hosts') setPopup(undefined)
      after?.()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  function configure(kind: 'method' | 'case' | 'resource', keys: string[], enabled: boolean) {
    change(async () => {
      await api('settings', { kind, keys, enabled })
      return popup && kind !== 'resource'
        ? () => go(kind === 'case' ? 'Test cases' : 'Testing methods')
        : undefined
    })
  }
  function launch(cases: string[], assignments: string[], requestId: string) {
    change(async () => {
      const versions = Object.fromEntries(
        data!.cases.filter((c) => cases.includes(c.key)).map((c) => [c.key, c.version]),
      )
      const { id } = await api<{ id: string }>('runs', { cases, assignments, versions, requestId })
      return () => viewRun(id)
    })
  }
  const close = () => {
    if (!busy) {
      setPopup(undefined)
      setError('')
    }
  }
  const available = data.cases.filter((c) => !c.active)
  const alert = error && (
    <div className="error" role="alert">
      {error}
      <button className="icon" aria-label="Dismiss" onClick={() => setError('')}>
        <X />
      </button>
    </div>
  )
  return (
    <>
      <header>
        <div className="brand">
          <img src="/wing.svg" alt="" width={30} height={30} />
          AirStrike
        </div>
        <span className="divider" />
        <button className="target" onClick={() => review({ kind: 'hosts', keys: [] })}>
          <Box size={17} />
          {data.name}
          <ChevronDown size={14} />
        </button>
        <nav>
          {pages.map(([tab, Icon]) => (
            <button
              key={tab}
              aria-current={page === tab ? 'page' : undefined}
              onClick={() => {
                go(tab)
                if (tab === 'Test runs') openRun(live?.id ?? '')
              }}
            >
              <Icon size={17} />
              {tab}
              {tab === 'Test runs' && live && <span className="dot" />}
            </button>
          ))}
        </nav>
        <button
          className="panel"
          aria-label="Toggle assistant"
          aria-expanded={sidebar}
          onClick={() => show(!sidebar)}
        >
          <PanelRight size={18} />
          {!sidebar && <span>Assistant</span>}
        </button>
      </header>
      <div className="layout">
        <main key={page}>
          <div className="workspace">
            {!popup && alert}
            {page === 'Test cases' ? (
              <Cases
                data={data}
                busy={busy}
                configure={configure}
                plan={plan}
                showRun={viewRun}
                revise={author}
                add={() => review({ kind: 'add', keys: [] })}
              />
            ) : page === 'Testing methods' ? (
              <Methods data={data} busy={busy} configure={configure} />
            ) : (
              <Runs
                runs={data.runs}
                review={{
                  refresh,
                  investigate: (d) => {
                    focusResult(d)
                    show(true)
                  },
                }}
                open={openRun}
                current={current}
                plan={() => plan(data.cases.filter((c) => enabled(data, c)).map((c) => c.key))}
              />
            )}
          </div>
        </main>
        {sidebar && <button className="scrim" aria-label="Dismiss assistant" onClick={() => show(false)} />}
        <Assistant
          compose={compose}
          focus={focus}
          clear={() => focusResult(undefined)}
          data={data}
          visible={sidebar}
          close={() => show(false)}
          review={review}
        />
      </div>
      {popup?.kind === 'hosts' && (
        <Modal title={data.name + ' hosts'} close={close}>
          {alert}
          {data.hosts.map((h) => (
            <section key={h.key}>
              <h3 className="host-name">
                <Server size={16} />
                {h.name} <small>{h.detail}</small>
              </h3>
              {assignments(data, [])
                .filter((a) => a.host === h)
                .map((a) => (
                  <div className="option" key={a.key}>
                    <div>
                      <strong>{a.resource.name}</strong>
                      <p>{a.resource.detail}</p>
                    </div>
                    <button
                      disabled={busy}
                      role="switch"
                      aria-label={h.name + ' ' + a.resource.name}
                      aria-checked={!a.disabled}
                      onClick={() => configure('resource', [a.key], a.disabled)}
                    >
                      <span />
                    </button>
                  </div>
                ))}
            </section>
          ))}
        </Modal>
      )}
      {popup?.kind === 'run' && (
        <Modal title="Run tests" close={close}>
          {alert}
          <ReviewRun data={data} keys={popup.keys} launch={launch} busy={busy} close={close} />
        </Modal>
      )}
      {popup?.kind === 'draft' && (
        <Modal title={popup.preview.version > 1 ? 'Review revision' : 'Review new case'} close={close}>
          {alert}
          <Preview test={popup.preview} data={data} />
          <div className="modal-actions">
            <button onClick={close}>Cancel</button>
            <button
              className="primary"
              disabled={busy}
              onClick={() =>
                change(async () => {
                  const saved = await api<Test>('drafts/' + popup.token + '/approve', {})
                  return () => {
                    go('Test cases')
                    plan([saved.key])
                  }
                })
              }
            >
              {popup.preview.version > 1 ? 'Save revision' : 'Save case'}
            </button>
          </div>
        </Modal>
      )}
      {popup && (popup.kind === 'add' || popup.kind === 'enable') && (
        <Modal title={popup.kind === 'add' ? 'Add cases' : 'Enable methods'} close={close}>
          {alert}
          {popup.kind === 'add' && (
            <button className="secondary" onClick={() => author()}>
              Design with assistant
            </button>
          )}
          {popup.kind === 'add' && available.length > 0 && <h3>Available cases</h3>}
          {(popup.kind === 'add' ? available : data.methods.filter((m) => !m.enabled)).map((item) => (
            <label className="option" key={item.key}>
              <input
                type="checkbox"
                checked={popup.keys.includes(item.key)}
                onChange={(e) =>
                  setPopup({
                    ...popup,
                    keys: e.target.checked
                      ? [...popup.keys, item.key]
                      : popup.keys.filter((k) => k !== item.key),
                  })
                }
              />
              <div>
                <strong>{item.name}</strong>
                <p>{'expected' in item ? item.expected : item.description}</p>
              </div>
            </label>
          ))}
          <div className="modal-actions">
            <button onClick={close}>Cancel</button>
            <button
              className="primary"
              disabled={busy || !popup.keys.length}
              onClick={() => configure(popup.kind === 'add' ? 'case' : 'method', popup.keys, true)}
            >
              {popup.kind === 'add' ? 'Add cases' : 'Enable methods'}
            </button>
          </div>
        </Modal>
      )}
    </>
  )
}

function Preview({ test, data }: { test: Test; data: Workspace }) {
  const prior = data.cases.find((c) => c.key === test.key)
  const removed =
    prior?.operations?.filter(
      (op) =>
        !test.operations?.some((o) => o.key === op.key && o.expected === op.expected && o.name === op.name),
    ) ?? []
  const added = test.operations?.filter((op) => !prior?.operations?.some((o) => o.key === op.key)) ?? []
  const names = (t: Test) =>
    data.resources
      .filter((r) => t.resources.includes(r.key))
      .map((r) => r.name)
      .join(', ')
  return (
    <div className="preview">
      <strong>{test.name}</strong>
      <p>
        {test.category} · <Technique method={data.methods.find((m) => m.key === test.method)!} />
      </p>
      <table className="mapping">
        <thead>
          <tr>
            <th>Host</th>
            <th>Resource</th>
          </tr>
        </thead>
        <tbody>
          {assignments(data, [test])
            .filter((a) => a.tests.length && !a.disabled)
            .map((a) => (
              <tr key={a.key}>
                <td>{a.host.name}</td>
                <td>{a.resource.name}</td>
              </tr>
            ))}
        </tbody>
      </table>
      {prior && (
        <div className="prior">
          {removed.length > 0 && (
            <p className="warning">Removed or changed checks · {removed.map((o) => o.name).join(', ')}</p>
          )}
          {names(test) !== names(prior) && (
            <p className="warning">
              Resources changed from {names(prior)} to {names(test)}.
            </p>
          )}
          {added.length > 0 && <p>Added · {added.map((o) => o.name).join(', ')}</p>}
          <details>
            <summary>Compare with current version</summary>
            <Spec test={prior} />
          </details>
          <h3>Proposed revision</h3>
        </div>
      )}
      <Spec test={test} />
    </div>
  )
}

// Plain HTTP on a LAN lacks crypto.randomUUID(). The API accepts compact UUIDs.
function requestId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16))
  bytes[6] = (bytes[6] & 0x0f) | 0x40
  bytes[8] = (bytes[8] & 0x3f) | 0x80
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('')
}

function ReviewRun({
  data,
  keys,
  launch,
  busy,
  close,
}: {
  data: Workspace
  keys: string[]
  launch: (cases: string[], hosts: string[], id: string) => void
  busy: boolean
  close: () => void
}) {
  const tests = data.cases.filter((t) => keys.includes(t.key) && enabled(data, t))
  const choices = assignments(data, tests).filter((a) => a.tests.length && !a.disabled)
  const [picked, select] = useState(choices.map((a) => a.key))
  const [id, setId] = useState(requestId)
  const scope = choices.filter((a) => picked.includes(a.key))
  const selected = tests.filter((t) => scope.some((a) => a.tests.includes(t)))
  const total = scope.reduce((n, a) => n + a.tests.length, 0)
  return (
    <>
      <details className="scope">
        <summary>
          {count(selected.length, 'case')} · {count(total, 'check')}
        </summary>
        <ul>
          {selected.map((t) => (
            <li key={t.key}>{t.name}</li>
          ))}
        </ul>
      </details>
      {data.hosts
        .filter((h) => choices.some((a) => a.host === h))
        .map((h) => {
          const rows = choices.filter((a) => a.host === h)
          return (
            <fieldset key={h.key}>
              <legend>
                <label className="host-name">
                  <input
                    type="checkbox"
                    disabled={busy}
                    checked={rows.every((a) => picked.includes(a.key))}
                    ref={(el) => {
                      if (el) el.indeterminate = !el.checked && rows.some((a) => picked.includes(a.key))
                    }}
                    onChange={(e) => {
                      const other = picked.filter((k) => !rows.some((a) => a.key === k))
                      select(e.target.checked ? [...other, ...rows.map((a) => a.key)] : other)
                      setId(requestId())
                    }}
                  />
                  {h.name}
                </label>
              </legend>
              {rows.map((a) => (
                <label className="option" key={a.key}>
                  <input
                    type="checkbox"
                    disabled={busy}
                    checked={picked.includes(a.key)}
                    onChange={(e) => {
                      select(e.target.checked ? [...picked, a.key] : picked.filter((k) => k !== a.key))
                      setId(requestId())
                    }}
                  />
                  <div>
                    <strong>{a.resource.name}</strong>
                    <p>{a.resource.detail}</p>
                  </div>
                  <span>{count(a.tests.length, 'case')}</span>
                </label>
              ))}
            </fieldset>
          )
        })}
      {total > 100 && <p>Choose up to 100 checks.</p>}
      {!tests.length && <p>Enable a method with an active test case first.</p>}
      {selected.length < tests.length && (
        <p>{count(tests.length - selected.length, 'case')} excluded by resource selection.</p>
      )}
      <div className="modal-actions">
        <button onClick={close}>Cancel</button>
        <button
          className="primary"
          disabled={busy || !selected.length || total > 100}
          onClick={() =>
            launch(
              selected.map((t) => t.key),
              scope.map((a) => a.key),
              id,
            )
          }
        >
          <Play fill="currentColor" />
          Start run
        </button>
      </div>
    </>
  )
}
createRoot(document.getElementById('root')!).render(<App />)
