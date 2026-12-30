import { createContext, useContext } from 'react'
import type {
  Binding,
  Catalog,
  Definition,
  Labels,
  Me,
  Run,
  RunSummary,
  Target,
  TargetDetail,
} from './generated'
import type { TargetApi } from './api'
import type { Page, TargetRoute } from './routes'

export type Selection = {
  host_id?: string
  campaign_id?: string
  case_id?: string
  matrix_id?: string
  variant?: Labels
}
export type Navigate = (page: Page, id?: string, sub?: string) => void
export type Notify = (message: string, tone?: 'success' | 'danger' | 'info') => void

export type Workspace = {
  me: Me
  target: Target
  snapshot: TargetDetail
  catalog: Catalog
  runs: RunSummary[]
  openRuns: RunSummary[]
  hasOlderRuns: boolean
  loadOlderRuns: () => Promise<void>
  loadingOlder: boolean
  olderError: string
  latestRun: Run | null
  bindings: Binding[]
  revision: number
  route: TargetRoute
  api: TargetApi
  eventTick: number
  canWrite: boolean
  isOwner: boolean
  stale: boolean
  refresh: () => Promise<void>
  watchReferences: (id: string, reload: () => void) => () => void
  navigate: Navigate
  launch: (selection?: Selection) => void
  notice: Notify
  saveDefinition: (next: Definition, reason: string, baseRevision?: number) => Promise<void>
  ask: (context: string) => void
  chatContext: string
  clearChatContext: () => void
}

export const WorkspaceContext = createContext<Workspace | null>(null)

export function useWorkspace() {
  const workspace = useContext(WorkspaceContext)
  if (!workspace) throw new Error('This view needs an active Target.')
  return workspace
}
