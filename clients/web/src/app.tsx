import {
  Component,
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ComponentType,
  type ReactNode,
} from 'react'
import { X } from 'lucide-react'
import { ApiError } from './api'
import { MatrixDrafts } from './features/matrix/drafts'
import { TargetDirectory } from './features/targets/directory'
import { pages, pathFor, useRoute, type Page, type TargetRoute } from './routes'
import { Appearance } from './shell/appearance'
import { ChatDockContext, useDockState } from './shell/chatDock'
import { ChatLayout } from './shell/ChatLayout'
import { useTargetMonitor } from './shell/monitor'
import { Frame } from './shell/navigation'
import { Loading, SessionGate, type Session } from './shell/session'
import { Button, Empty, IconButton, Notice } from './ui'
import {
  WorkspaceContext,
  type Navigate,
  type Notify,
  type Selection,
  type Workspace,
} from './workspace'
import './app.css'

function view<K extends string>(load: () => Promise<Record<K, ComponentType>>, key: K) {
  return lazy(async () => ({ default: (await load())[key] }))
}
const views = {
  overview: view(() => import('./features/overview'), 'OverviewPage'),
  hosts: view(() => import('./features/resources'), 'HostsPage'),
  campaigns: view(() => import('./features/resources'), 'CampaignsPage'),
  matrix: view(() => import('./features/matrix'), 'MatrixPage'),
  cases: view(() => import('./features/matrix'), 'CasesPage'),
  runs: view(() => import('./features/execution'), 'RunsPage'),
  results: view(() => import('./features/execution'), 'ResultsPage'),
  agents: view(() => import('./features/agents'), 'AgentsPage'),
  programs: view(() => import('./features/agents'), 'ProgramsPage'),
  incidents: view(() => import('./features/agents'), 'IncidentsPage'),
  settings: view(() => import('./features/settings'), 'SettingsPage'),
} satisfies Record<Exclude<Page, 'chat'>, ComponentType>
const Chat = view(() => import('./features/agents'), 'ChatPage')
const Launch = lazy(async () => ({ default: (await import('./features/launch')).LaunchDialog }))

type Feedback = { message: string; tone: Parameters<Notify>[1] }

function TargetWorkspace({ route: requested, session }: { route: TargetRoute; session: Session }) {
  const { targetId } = requested
  // Old bookmarks can still open a conversation, but chat is never a page.
  const page = requested.page === 'chat' ? 'overview' : requested.page
  const route: TargetRoute = requested.page === 'chat' ? { targetId, page } : requested
  const dock = useDockState(targetId, page)
  const { show } = dock
  const { data, feed, error, eventTick, loadingOlder, olderError } = useTargetMonitor(
    session.api,
    targetId,
  )
  const [selection, setSelection] = useState<Selection>()
  const [feedback, setFeedback] = useState<Feedback>()
  const mounted = useRef(true)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  useEffect(() => {
    setSelection(undefined)
  }, [page])
  useEffect(() => {
    if (requested.page === 'chat') {
      show(requested.id, requested.sub, '')
      window.location.replace(pathFor(targetId))
    }
  }, [requested.page, requested.id, requested.sub, show, targetId])
  useEffect(() => {
    if (!feedback) return
    const timer = setTimeout(
      () => setFeedback(undefined),
      feedback.tone === 'danger' ? 10_000 : 4_000,
    )
    return () => clearTimeout(timer)
  }, [feedback])

  const navigate = useCallback<Navigate>(
    (next, id, sub) => {
      if (!mounted.current) return
      if (next === 'chat') show(id, sub, '')
      else location.hash = pathFor(targetId, next, id, sub)
    },
    [targetId, show],
  )
  const notice = useCallback<Notify>(
    (message, tone = 'success') => setFeedback({ message, tone }),
    [],
  )

  if (!data || !feed)
    return error ? (
      <Empty
        title="Could not open this Target"
        description={error}
        action={
          <>
            <a className="btn" href="#/targets">
              All Targets
            </a>
            <Button variant="primary" onClick={() => void feed?.refresh()}>
              Try again
            </Button>
          </>
        }
      />
    ) : (
      <Loading label="Opening Target" />
    )

  const { target } = data.snapshot
  const { api, refresh } = feed
  const canWrite = !error && !target.archived && ['owner', 'operator'].includes(target.access)
  const workspace: Workspace = {
    ...data,
    target,
    revision: target.revision,
    api,
    refresh,
    loadingOlder,
    olderError,
    loadOlderRuns: feed.loadOlderRuns,
    watchReferences: feed.watchReferences,
    eventTick,
    route,
    navigate,
    notice,
    me: session.me,
    catalog: session.catalog,
    stale: !!error,
    canWrite,
    isOwner: canWrite && target.access === 'owner',
    launch: (scope) => {
      if (canWrite) setSelection(scope ?? {})
    },
    chatContext: dock.reference,
    clearChatContext: dock.clear,
    ask: (context) => show(undefined, undefined, context),
    saveDefinition: async (definition, reason, revision = target.revision) => {
      if (!canWrite) throw new Error('Reconnect and verify operator access to save changes.')
      if (revision !== target.revision)
        throw new Error('The Target changed. Reopen its latest revision before saving.')
      try {
        await api.save({ definition, reason, revision })
      } catch (err) {
        if (err instanceof ApiError && (err.status === 409 || err.status === 403 || !err.status))
          void refresh()
        throw err
      }
      await refresh()
    },
  }
  const View = views[page]
  return (
    <WorkspaceContext.Provider value={workspace}>
      <ChatDockContext.Provider value={dock}>
        <ChatLayout
          chat={
            <Boundary>
              <Suspense fallback={<Loading label="Opening chat" />}>
                <Chat />
              </Suspense>
            </Boundary>
          }
        >
          <Frame session={session} error={error}>
            <Boundary key={page}>
              <Suspense fallback={<Loading label={'Opening ' + pages[page]} />}>
                <View />
              </Suspense>
              {selection && (
                <Suspense fallback={<Loading label="Opening launch controls" />}>
                  <Launch selection={selection} onClose={() => setSelection(undefined)} />
                </Suspense>
              )}
            </Boundary>
          </Frame>
        </ChatLayout>
      </ChatDockContext.Provider>
      {feedback && (
        <div className="feedback">
          <Notice tone={feedback.tone}>
            <div className="spread">
              {feedback.message}
              <IconButton label="Dismiss" small icon={X} onClick={() => setFeedback(undefined)} />
            </div>
          </Notice>
        </div>
      )}
    </WorkspaceContext.Provider>
  )
}

class Boundary extends Component<{ children: ReactNode }> {
  state = { failed: false }
  static getDerivedStateFromError() {
    return { failed: true }
  }
  render() {
    return this.state.failed ? (
      <Empty
        title="This view could not load"
        description="Reload the workspace to reconnect. Accepted runs continue on the server."
        action={<Button onClick={() => location.reload()}>Reload</Button>}
      />
    ) : (
      this.props.children
    )
  }
}

function Router({ session }: { session: Session }) {
  const route = useRoute()
  useEffect(() => {
    const title =
      'targetId' in route
        ? pages[route.page]
        : route.page === 'targets'
          ? 'Targets'
          : 'Page unavailable'
    document.title = title + ' · AirStrike'
    return () => {
      document.title = 'AirStrike'
    }
  }, [route.page])
  if ('targetId' in route)
    return <TargetWorkspace key={route.targetId} session={session} route={route} />
  if (route.page === 'targets') return <TargetDirectory session={session} />
  return (
    <Empty
      title="This page does not exist"
      action={
        <a href="#/targets" className="btn">
          All Targets
        </a>
      }
    />
  )
}

export function App() {
  return (
    <Boundary>
      <Appearance>
        <SessionGate>
          {(session) => (
            <MatrixDrafts>
              <Router session={session} />
            </MatrixDrafts>
          )}
        </SessionGate>
      </Appearance>
    </Boundary>
  )
}
