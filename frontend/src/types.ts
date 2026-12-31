import type { ThemeId } from './theme'

export type Stage = 'understand' | 'inspect' | 'scope' | 'describe' | 'implement' | 'maintain'
export interface Profile {
  user: string
  theme: ThemeId
  workflow: Record<Stage, boolean>
}

export interface Target {
  id: string
  build: string
  runners: string[]
  capabilities: string[]
  resources: string[]
}

export interface Settings {
  name: string
  source: string
  tests: string
  inputs: {
    kind: 'service' | 'application' | 'package' | 'documentation'
    location: string
    description: string
  }[]
  include: string[]
  exclude: string[]
  inspect_tests: boolean
  targets: string[]
  budget: {
    max_cases: number
    max_agent_turns: number
    parallel: number
    timeout_secs: number
    runner_secs: number
    max_bytes: number
  }
  notes: string
}

export interface Product extends Settings {
  id: string
  head: string
  source_revision: string
  updated_at: string
}

export type Section = 'projects' | 'plan' | 'suites' | 'runs' | 'profile'
export type Params = Record<string, string>
export type Navigate = (page: Section, params?: Params) => void

/** Stable IDs from the current view. Never attach a form value or a row number. */
export interface Context {
  suite?: string
  case_id?: string
  revision?: string
  variant?: string
  check_id?: string
  run?: string
  object_id?: string
  filters?: Record<string, string>
  focused_field?: string
  draft?: boolean
  dirty?: boolean
}

interface ViewProps {
  navigate: Navigate
  setContext: (context: Context) => void
}

export interface PageProps extends ViewProps {
  product: Product
  params: Params
  refreshKey: number
  refresh: () => void
}

export interface ProjectsProps extends ViewProps {
  products: Product[]
  params: Params
  selectProduct: (product: Product) => void
  refresh: () => void
}

export interface ProfileProps extends ViewProps {
  theme: ThemeId
  setTheme: (theme: ThemeId) => void
}

export interface ChatProps extends PageProps {
  context: Context
  page: Section
  open: boolean
  onClose: () => void
}
