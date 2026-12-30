import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import {
  ArrowLeft,
  ArrowUpRight,
  Bot,
  ChartNoAxesCombined,
  Check,
  ChevronDown,
  CircleAlert,
  CodeXml,
  FolderKanban,
  GitBranch,
  Grid3X3,
  Layers,
  LayoutDashboard,
  ListChecks,
  Menu,
  MessageCircle,
  Play,
  Radio,
  ScrollText,
  Search,
  Server,
  Settings,
  ShieldCheck,
  type LucideIcon,
} from 'lucide-react'
import { TargetGlyph, useDirectory } from '../features/targets/directory'
import { pages, pathFor, uuid, type Page } from '../routes'
import { Button, Dialog, Drawer, IconButton, Notice, humanize, shortId } from '../ui'
import { useWorkspace } from '../workspace'
import { AccountButton } from './account'
import { Brand, ThemeButton } from './appearance'
import { ChatToggle } from './ChatLayout'
import { HistoryControl } from './HistoryControl'
import type { Session } from './session'
import './navigation.css'

const icons: Record<Page, LucideIcon> = {
  overview: LayoutDashboard,
  chat: MessageCircle,
  hosts: Server,
  matrix: Grid3X3,
  cases: ListChecks,
  campaigns: Layers,
  runs: Radio,
  results: ChartNoAxesCombined,
  incidents: CircleAlert,
  agents: Bot,
  programs: CodeXml,
  settings: Settings,
}

const groups: [string, Page[]][] = [
  ['', ['overview']],
  ['Test Design', ['hosts', 'matrix', 'cases', 'campaigns']],
  ['Test Execution', ['runs', 'results', 'incidents']],
  ['Automation', ['agents', 'programs']],
]

function Navigation({
  session,
  switchTarget,
  close,
}: {
  session: Session
  switchTarget: () => void
  close?: () => void
}) {
  const { route, target, runs, openRuns } = useWorkspace()
  const active = (openRuns ?? runs).filter((run) =>
    ['queued', 'running', 'stopping', 'aborting'].includes(run.status),
  ).length
  const link = (page: Page) => {
    const Icon = icons[page]
    return (
      <a
        key={page}
        href={pathFor(target.id, page)}
        aria-current={page === route.page ? 'page' : undefined}
        onClick={close}
      >
        <Icon size={17} aria-hidden />
        {pages[page]}
        {page === 'runs' && active > 0 && (
          <span className="nav-active-runs" title="Active runs">
            {active}
          </span>
        )}
      </a>
    )
  }
  return (
    <div className="navigation">
      {!close && (
        <a href="#/targets" aria-label="All Targets" className="nav-brand">
          <Brand />
        </a>
      )}
      <button
        type="button"
        className="nav-target"
        aria-label={'Switch Target, current Target ' + target.name}
        onClick={() => {
          close?.()
          switchTarget()
        }}
      >
        <TargetGlyph id={target.id} />
        <span className="truncate" title={target.name}>
          {target.name}
        </span>
        <ChevronDown size={15} aria-hidden />
      </button>
      <nav aria-label="Target workspaces">
        {groups.map(([title, items]) => (
          <div key={title}>
            {title && <h2>{title}</h2>}
            {items.map(link)}
          </div>
        ))}
        <div>{link('settings')}</div>
      </nav>
      <div className="nav-account spread">
        <AccountButton session={session} />
        <ThemeButton compact />
      </div>
    </div>
  )
}

type Place = { name: string; identifier?: string; section: string; href: string; icon: LucideIcon }

function Jump({
  title,
  items,
  close,
  children,
  partialTarget,
}: {
  title: string
  items: Place[]
  close: () => void
  children?: ReactNode
  partialTarget?: string
}) {
  const [query, setQuery] = useState('')
  const [cursor, setCursor] = useState(0)
  const input = useRef<HTMLInputElement>(null)
  const listId = useId()
  const needle = query.trim().toLowerCase()
  const matches = items
    .filter(({ name, section, identifier }) =>
      [name, section, identifier].join(' ').toLowerCase().includes(needle),
    )
    .sort(
      (a, b) =>
        Number(b.identifier?.toLowerCase() === needle) -
        Number(a.identifier?.toLowerCase() === needle),
    )
    .slice(0, 50)
  if (partialTarget && uuid.test(needle)) {
    const href = pathFor(partialTarget, 'runs', needle)
    if (!matches.some((item) => item.href === href))
      matches.push({
        name: 'Open run ' + shortId(needle),
        identifier: needle,
        section: 'By ID',
        href,
        icon: ScrollText,
      })
  }
  const selected = Math.min(cursor, matches.length - 1)
  const current = matches[selected]

  useEffect(() => {
    input.current?.focus()
  }, [])
  useEffect(() => {
    document.getElementById(listId + '-' + selected)?.scrollIntoView?.({ block: 'nearest' })
  }, [listId, selected])

  return (
    <Dialog title={title} onClose={close}>
      <div className="jump">
        <div className="search-field">
          <Search size={16} aria-hidden />
          <input
            ref={input}
            role="combobox"
            placeholder="Search…"
            aria-label={title}
            value={query}
            aria-expanded
            aria-autocomplete="list"
            aria-controls={listId}
            aria-activedescendant={current ? listId + '-' + selected : undefined}
            onChange={(e) => {
              setQuery(e.target.value)
              setCursor(0)
            }}
            onKeyDown={(event) => {
              if (!current || event.nativeEvent.isComposing) return
              const direction = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0
              if (direction) {
                event.preventDefault()
                setCursor((selected + direction + matches.length) % matches.length)
              } else if (event.key === 'Enter') {
                event.preventDefault()
                close()
                location.hash = current.href
              }
            }}
          />
        </div>
        <div role="listbox" aria-label="Destinations" id={listId}>
          {matches.map(({ name, identifier, href, section, icon: Icon }, index) => (
            <a
              href={href}
              title={identifier}
              aria-label={name + ', ' + section}
              key={href}
              role="option"
              tabIndex={-1}
              id={listId + '-' + index}
              aria-selected={index === selected}
              onClick={close}
            >
              <Icon size={16} aria-hidden />
              <span className="truncate">{name}</span>
              <span className="small-text muted">{section}</span>
            </a>
          ))}
        </div>
        {matches.length === 0 && (
          <p className="muted">{partialTarget ? 'No matches in loaded items' : 'No matches'}</p>
        )}
        {children}
      </div>
    </Dialog>
  )
}

function TargetSwitcher({ session, close }: { session: Session; close: () => void }) {
  const { targets, error, loading } = useDirectory(session.api)
  const { target } = useWorkspace()
  const items: Place[] = (targets ?? []).map((t) => ({
    name: t.name,
    identifier: t.id,
    href: pathFor(t.id),
    icon: t.id === target.id ? Check : FolderKanban,
    section: t.archived ? 'Archived' : humanize(t.access),
  }))
  items.push({ name: 'All Targets', href: '#/targets', section: 'Directory', icon: ArrowLeft })
  return (
    <Jump title="Switch Target" close={close} items={items}>
      {loading && <p className="muted">Loading Targets…</p>}
      {error && <Notice tone="danger">{error}</Notice>}
    </Jump>
  )
}

function QuickFind({ close }: { close: () => void }) {
  const {
    target,
    snapshot: { definition },
    runs,
    hasOlderRuns,
    openRuns,
  } = useWorkspace()
  const items: Place[] = (Object.keys(pages) as Page[])
    .filter((page) => page !== 'chat')
    .map((page) => ({
      name: pages[page],
      identifier: page === 'hosts' ? 'Hosts' : undefined,
      section: 'Page',
      href: pathFor(target.id, page),
      icon: icons[page],
    }))
  for (const key of ['cases', 'hosts', 'campaigns', 'agents'] as const) {
    for (const item of definition[key])
      items.push({
        name: item.name || item.key,
        identifier: item.key,
        section: key === 'hosts' ? 'Host' : pages[key],
        href: pathFor(target.id, key, item.key),
        icon: icons[key],
      })
  }
  for (const item of definition.resources)
    items.push({
      name: item.name || item.key,
      identifier: item.key,
      section: 'Resource',
      href: pathFor(target.id, 'hosts', '~resource', item.key),
      icon: icons.hosts,
    })
  for (const item of definition.matrices ?? [])
    items.push({
      name: item.name || item.key,
      identifier: item.key,
      section: pages.matrix,
      href: pathFor(target.id, 'matrix', undefined, JSON.stringify({ matrix: item.key })),
      icon: icons.matrix,
    })
  for (const item of definition.behaviors)
    items.push({
      name: item.name || item.key,
      identifier: item.key,
      section: 'Expected behavior',
      href: pathFor(target.id, 'matrix', undefined, item.key),
      icon: icons.matrix,
    })
  const knownRuns = new Set(runs.map((run) => run.id))
  for (const run of [...runs, ...(openRuns ?? []).filter((item) => !knownRuns.has(item.id))])
    items.push({
      name: shortId(run.id),
      identifier: run.id,
      section: 'Run',
      href: pathFor(target.id, 'runs', run.id),
      icon: ScrollText,
    })
  items.push({ name: 'All Targets', section: 'Directory', href: '#/targets', icon: ArrowUpRight })
  return (
    <Jump
      title="Quick find"
      items={items}
      close={close}
      partialTarget={hasOlderRuns ? target.id : undefined}
    >
      <HistoryControl />
    </Jump>
  )
}

export function Frame({
  session,
  error,
  children,
}: {
  session: Session
  error: string
  children: ReactNode
}) {
  const { target, route, launch, canWrite, stale, refresh } = useWorkspace()
  const [panel, setPanel] = useState<'nav' | 'targets' | 'find'>()
  const content = useRef<HTMLElement>(null)
  const close = () => setPanel(undefined)
  const reason = stale
    ? 'Reconnect before starting a run.'
    : target.archived
      ? 'This Target is archived.'
      : !canWrite
        ? 'Operator access is required to start a run.'
        : undefined
  useEffect(() => {
    const handle = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== 'k') return
      if (document.querySelector('dialog[open][aria-modal="true"]')) return
      event.preventDefault()
      setPanel('find')
    }
    window.addEventListener('keydown', handle)
    return () => window.removeEventListener('keydown', handle)
  }, [])
  useEffect(() => {
    close()
    content.current?.focus({ preventScroll: true })
    window.scrollTo({ top: 0 })
  }, [route.page])
  return (
    <div className="workbench">
      <a
        href="#content"
        className="skip-nav"
        onClick={(e) => {
          e.preventDefault()
          content.current?.focus()
        }}
      >
        Skip to content
      </a>
      <aside>
        <Navigation session={session} switchTarget={() => setPanel('targets')} />
      </aside>
      <div className="work-area">
        <header className="work-header spread">
          <div className="work-location row">
            <IconButton
              icon={Menu}
              label="Navigation"
              className="nav-mobile"
              onClick={() => setPanel('nav')}
            />
            <span className="work-name truncate">{target.name}</span>
            <span
              className="row work-revision"
              title={target.source_revision || 'Source revision not set'}
            >
              <GitBranch size={14} aria-hidden />
              <span className="truncate mono">{target.source_revision || 'Unpinned'}</span>
            </span>
            <span className="row work-access">
              <ShieldCheck size={14} aria-hidden />
              {humanize(target.access)}
            </span>
          </div>
          <div className="work-actions row">
            <button
              type="button"
              className="quick-find btn quiet"
              onClick={() => setPanel('find')}
              aria-label="Quick find"
              aria-keyshortcuts="Control+k Meta+k"
            >
              <Search size={16} aria-hidden />
              <span>Quick find</span>
              <kbd>⌘ / Ctrl K</kbd>
            </button>
            <Button
              variant="primary"
              icon={Play}
              title={reason}
              disabled={!!reason}
              onClick={() => launch()}
            >
              Start run
            </Button>
            <ChatToggle />
          </div>
        </header>
        <main className="work-content" id="content" ref={content} tabIndex={-1}>
          {stale && (
            <Notice tone="warning">
              <div className="spread">
                <span>Showing stale data. {error}</span>
                <Button onClick={() => void refresh()} small>
                  Reconnect
                </Button>
              </div>
            </Notice>
          )}
          {target.archived && (
            <Notice tone="info">
              This Target is archived. An owner can restore it in Settings.
            </Notice>
          )}
          {children}
        </main>
      </div>
      {panel === 'nav' && (
        <Drawer title="Navigation" onClose={close}>
          <Navigation session={session} close={close} switchTarget={() => setPanel('targets')} />
        </Drawer>
      )}
      {panel === 'targets' && <TargetSwitcher session={session} close={close} />}
      {panel === 'find' && <QuickFind close={close} />}
    </div>
  )
}
