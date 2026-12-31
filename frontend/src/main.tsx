import { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { Box, ChevronDown, ClipboardList, History, Layers3, PanelRight, Play, Server, X } from 'lucide-react'
import { api, count, enabled, type Workspace, type Action } from './api'
import { Cases, Methods } from './Cases'
import { Runs } from './Runs'
import { Assistant } from './Assistant'
import { Modal } from './ui'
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
  const plan = (keys: string[]) => review({ kind: 'run', keys })
  async function change(operation: () => Promise<(() => void) | undefined>) {
    setBusy(true)
    setError('')
    try {
      const after = await operation()
      await refresh()
      setPopup(undefined)
      after?.()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  function configure(kind: 'method' | 'case', keys: string[], enabled: boolean) {
    change(async () => {
      await api('settings', { kind, keys, enabled })
      return popup ? () => go(kind === 'case' ? 'Test cases' : 'Testing methods') : undefined
    })
  }
  function launch(cases: string[], hosts: string[], requestId: string) {
    change(async () => {
      const { id } = await api<{ id: string }>('runs', { cases, hosts, requestId })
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
                add={() => review({ kind: 'add', keys: [] })}
              />
            ) : page === 'Testing methods' ? (
              <Methods data={data} busy={busy} configure={configure} />
            ) : (
              <Runs
                runs={data.runs}
                open={openRun}
                current={current}
                plan={() => plan(data.cases.filter((c) => enabled(data, c)).map((c) => c.key))}
              />
            )}
          </div>
        </main>
        {sidebar && <button className="scrim" aria-label="Dismiss assistant" onClick={() => show(false)} />}
        <Assistant data={data} visible={sidebar} close={() => show(false)} review={review} />
      </div>
      {popup?.kind === 'hosts' && (
        <Modal title={data.name + ' hosts'} close={close}>
          {data.hosts.map((h) => (
            <div className="option" key={h.key}>
              <Server size={18} />
              <div>
                <strong>{h.name}</strong>
                <p>{h.detail}</p>
              </div>
            </div>
          ))}
        </Modal>
      )}
      {popup?.kind === 'run' && (
        <Modal title="Run tests" close={close}>
          {alert}
          <ReviewRun data={data} keys={popup.keys} launch={launch} busy={busy} close={close} />
        </Modal>
      )}
      {popup && (popup.kind === 'add' || popup.kind === 'enable') && (
        <Modal title={popup.kind === 'add' ? 'Add cases' : 'Enable methods'} close={close}>
          {alert}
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
  const choices = data.hosts.filter((h) => tests.some((t) => t.hosts.includes(h.key)))
  const [hosts, select] = useState(choices.map((h) => h.key))
  const [id, setId] = useState(requestId)
  const selected = tests.filter((t) => t.hosts.some((h) => hosts.includes(h)))
  const total = selected.reduce((n, t) => n + t.hosts.filter((h) => hosts.includes(h)).length, 0)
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
      <h3>Hosts</h3>
      {choices.map((h) => (
        <label className="option" key={h.key}>
          <input
            type="checkbox"
            disabled={busy}
            checked={hosts.includes(h.key)}
            onChange={(e) => {
              select(e.target.checked ? [...hosts, h.key] : hosts.filter((k) => k !== h.key))
              setId(requestId())
            }}
          />
          <div>
            <strong>{h.name}</strong>
            <p>{h.detail}</p>
          </div>
          <span>{count(tests.filter((c) => c.hosts.includes(h.key)).length, 'case')}</span>
        </label>
      ))}
      {!tests.length && <p>Enable a method with an active test case first.</p>}
      {selected.length < tests.length && (
        <p>{count(tests.length - selected.length, 'case')} excluded by host selection.</p>
      )}
      <div className="modal-actions">
        <button onClick={close}>Cancel</button>
        <button
          className="primary"
          disabled={busy || !selected.length}
          onClick={() =>
            launch(
              selected.map((t) => t.key),
              hosts,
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
