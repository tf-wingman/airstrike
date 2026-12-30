import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowUpRight,
  ChevronLeft,
  ChevronRight,
  FolderKanban,
  PanelRightClose,
  Plus,
  RefreshCw,
} from 'lucide-react'
import type { Api } from '../../api'
import type { RunSummary, Target } from '../../generated'
import { pathFor } from '../../routes'
import { AccountButton } from '../../shell/account'
import { Brand, ThemeButton } from '../../shell/appearance'
import { ChatDockContext, useChatDock, useDockState } from '../../shell/chatDock'
import { ChatLayout, ChatToggle } from '../../shell/ChatLayout'
import { Loading, type Session } from '../../shell/session'
import {
  Button,
  Empty,
  IconButton,
  Notice,
  Search,
  Status,
  errorMessage,
  humanize,
  timeAgo,
  timestamp,
} from '../../ui'
import { NewTarget } from './metadata'
import './directory.css'

export function TargetGlyph({ id }: { id: string }) {
  const bits = parseInt(id.slice(-7), 16)
  return (
    <svg className="target-glyph" aria-hidden width="32" height="32" viewBox="-1 -1 7 7">
      {Array.from({ length: 25 }, (_, i) => {
        const x = i % 5
        const y = Math.floor(i / 5)
        const offset = y * 3 + Math.abs(x - 2)
        return (
          <rect
            key={i}
            x={x}
            y={y}
            rx=".12"
            width=".91"
            height=".91"
            opacity={(bits >> offset) & 1 ? 1 : 0.12}
          />
        )
      })}
    </svg>
  )
}

export function useDirectory(api: Api) {
  const [attempt, setAttempt] = useState(0)
  const [targets, setTargets] = useState<Target[]>()
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(true)
  useEffect(() => {
    const request = new AbortController()
    setLoading(true)
    api
      .targets(request.signal)
      .then((items) => {
        if (request.signal.aborted) return
        setTargets(items)
        setError('')
      })
      .catch((reason) => {
        if (!request.signal.aborted) setError(errorMessage(reason))
      })
      .finally(() => {
        if (!request.signal.aborted) setLoading(false)
      })
    return () => request.abort()
  }, [api, attempt])
  return { targets, error, loading, refresh: () => setAttempt((value) => value + 1) }
}

type Activity = RunSummary | null | 'unknown'

function useActivity(api: Api, visible: Target[]) {
  const [activity, setActivity] = useState<Record<string, Activity>>({})
  useEffect(() => {
    const request = new AbortController()
    let index = 0
    async function worker() {
      while (index < visible.length && !request.signal.aborted) {
        const id = visible[index++].id
        const runs = await api
          .target(id)
          .runs({ limit: 1 }, request.signal)
          .catch(() => null)
        if (!request.signal.aborted) {
          setActivity((previous) => ({ ...previous, [id]: runs ? (runs[0] ?? null) : 'unknown' }))
        }
      }
    }
    for (let i = 0; i < 4; i++) void worker()
    return () => request.abort()
  }, [api, visible])
  return activity
}

function LastRun({ run }: { run?: Activity }) {
  if (run === undefined) return <span className="subtle">Checking…</span>
  if (run === null || run === 'unknown') {
    return <span className="subtle">{run === null ? 'No runs' : 'Unavailable'}</span>
  }
  return (
    <span className="row last-run">
      <Status status={run.status} />
      <span className="muted small-text" title={timestamp(run.created_at)}>
        {timeAgo(run.created_at)}
      </span>
      {run.counts.fail > 0 && <Status status="fail" label={`${run.counts.fail} failed`} />}
    </span>
  )
}

const pageSize = 20

function DirectoryChat({ targets, error, refresh, loading }: ReturnType<typeof useDirectory>) {
  const dock = useChatDock()
  const close = useRef<HTMLButtonElement>(null)
  const [query, setQuery] = useState('')
  const needle = query.trim().toLowerCase()
  const choices = targets?.filter(
    (t) => t.name.toLowerCase().includes(needle) || t.id.includes(needle),
  )
  useEffect(() => {
    if (dock.open) close.current?.focus({ preventScroll: true })
  }, [dock.open])
  return (
    <section className="directory-chat">
      <header className="spread">
        <h2>Chat</h2>
        <IconButton ref={close} icon={PanelRightClose} label="Collapse chat" onClick={dock.close} />
      </header>
      <div className="stack">
        {error ? (
          <div className="spread">
            Targets unavailable
            <Button small onClick={refresh} busy={loading}>
              Try again
            </Button>
          </div>
        ) : !targets ? (
          <Loading label="Loading Targets" />
        ) : !targets.length ? (
          <p className="muted">Chat will be available when you have access to a Target.</p>
        ) : (
          <>
            <p>Choose a Target to open its chat.</p>
            {(targets.length > 6 || query) && (
              <Search
                label="Find a Target for chat"
                placeholder="Search by name or ID…"
                value={query}
                onChange={setQuery}
              />
            )}
            <nav className="directory-list" aria-label="Chat by Target">
              {choices?.map((target) => (
                <a className="directory-row" key={target.id} href={pathFor(target.id, 'chat')}>
                  <span className="row">
                    <TargetGlyph id={target.id} />
                    <span className="directory-name">
                      <strong className="truncate" title={target.name}>
                        {target.name}
                      </strong>{' '}
                      <span className="muted small-text" title={target.id}>
                        {target.archived ? 'Archived' : humanize(target.access)} ·{' '}
                        {target.id.slice(-8)}
                      </span>
                    </span>
                  </span>
                  <ChevronRight size={16} aria-hidden />
                </a>
              ))}
            </nav>
            {!choices?.length && <p className="muted">No matching Targets</p>}
          </>
        )}
      </div>
    </section>
  )
}

export function TargetDirectory({ session }: { session: Session }) {
  const { api, me } = session
  const dock = useDockState('', 'targets')
  const directory = useDirectory(api)
  const { targets, error, loading, refresh } = directory
  const [creating, setCreating] = useState(false)
  const [search, setSearch] = useState('')
  const [filter, setFilter] = useState('active')
  const [page, setPage] = useState(0)
  const needle = search.trim().toLowerCase()
  const filtered = useMemo(
    () =>
      (targets ?? []).filter(
        (t) =>
          (filter === 'all' || t.archived === (filter === 'archived')) &&
          [t.name, t.description, t.source, t.source_revision].some((value) =>
            value.toLowerCase().includes(needle),
          ),
      ),
    [targets, filter, needle],
  )
  const offset = Math.max(0, Math.min(page, Math.ceil(filtered.length / pageSize) - 1)) * pageSize
  const visible = useMemo(() => filtered.slice(offset, offset + pageSize), [filtered, offset])
  const activity = useActivity(api, visible)

  useEffect(() => {
    if (creating) return
    const refreshWhenVisible = () => {
      if (!document.hidden) refresh()
    }
    const timer = window.setInterval(refreshWhenVisible, 30_000)
    document.addEventListener('visibilitychange', refreshWhenVisible)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', refreshWhenVisible)
    }
  }, [creating])

  const create = me.admin && (
    <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
      New Target
    </Button>
  )

  const content = (
    <div className="directory">
      <header>
        <div className="spread">
          <Brand />
          <div className="row">
            <AccountButton session={session} />
            <ThemeButton compact />
            <ChatToggle />
          </div>
        </div>
      </header>
      <main>
        <div className="page-header">
          <h1>Targets</h1>
          {targets && targets.length > 0 && create}
        </div>
        {error && (
          <Notice tone="danger">
            <div className="spread">
              {error}
              <Button small onClick={refresh} busy={loading}>
                Try again
              </Button>
            </div>
          </Notice>
        )}
        {!targets && loading && <Loading label="Loading Targets" />}
        {targets &&
          (targets.length === 0 ? (
            <Empty
              title={me.admin ? 'Create your first Target' : 'No Targets assigned'}
              icon={FolderKanban}
              description={
                me.admin
                  ? 'Register a project to manage its Hosts, test cases and runs together.'
                  : 'Ask a Target owner to grant access to your account.'
              }
              action={create}
            />
          ) : (
            <div className="stack">
              <div className="toolbar directory-filter">
                <Search
                  value={search}
                  label="Search Targets"
                  placeholder="Find a Target…"
                  onChange={(value) => {
                    setSearch(value)
                    setPage(0)
                  }}
                />
                <select
                  value={filter}
                  aria-label="Filter Targets"
                  onChange={(e) => {
                    setFilter(e.target.value)
                    setPage(0)
                  }}
                >
                  <option value="active">Active</option>
                  <option value="archived">Archived</option>
                  <option value="all">All Targets</option>
                </select>
                <IconButton
                  icon={RefreshCw}
                  label="Refresh Targets"
                  busy={loading}
                  onClick={refresh}
                />
              </div>
              {visible.length === 0 ? (
                <Empty title="No matching Targets" description="Try a different name or filter." />
              ) : (
                <div className="directory-list">
                  <div className="directory-row directory-head" aria-hidden>
                    <span>Target</span>
                    <span>Last run</span>
                    <span>Revision</span>
                    <span>Access</span>
                  </div>
                  {visible.map((target) => (
                    <a className="directory-row" key={target.id} href={pathFor(target.id)}>
                      <span className="row">
                        <TargetGlyph id={target.id} />
                        <span className="directory-name">
                          <strong className="truncate">{target.name}</strong>
                          <span className="muted truncate" title={target.source}>
                            {target.description ||
                              target.source ||
                              (target.archived ? 'Archived' : '')}
                          </span>
                        </span>
                      </span>
                      <LastRun run={activity[target.id]} />
                      <span className="mono small-text truncate" title={target.source_revision}>
                        {target.source_revision || '—'}
                      </span>
                      <span className="muted">
                        {target.archived ? 'Archived' : humanize(target.access)}
                      </span>
                      <ArrowUpRight size={16} aria-hidden />
                    </a>
                  ))}
                </div>
              )}
              {filtered.length > pageSize && (
                <div className="row directory-pages">
                  <span className="muted small-text">
                    {offset + 1}–{offset + visible.length} of {filtered.length}
                  </span>
                  <IconButton
                    icon={ChevronLeft}
                    label="Previous Targets"
                    disabled={!offset}
                    onClick={() => setPage(offset / pageSize - 1)}
                  />
                  <IconButton
                    icon={ChevronRight}
                    label="Next Targets"
                    disabled={offset + pageSize >= filtered.length}
                    onClick={() => setPage(offset / pageSize + 1)}
                  />
                </div>
              )}
            </div>
          ))}
      </main>
      {creating && <NewTarget api={api} close={() => setCreating(false)} />}
    </div>
  )
  return (
    <ChatDockContext.Provider value={dock}>
      <ChatLayout chat={<DirectoryChat {...directory} />}>{content}</ChatLayout>
    </ChatDockContext.Provider>
  )
}
