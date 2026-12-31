// Wire records mirror backend/cases. A missing expectation and a JSON null
// describe different cases. The resolved steps always come from the backend.
export type Value = string | number | boolean | null | Value[] | Values
export type Values = { [key: string]: Value }

interface Identity {
  schema_version: number
  id: string
  revision: number
  title: string
}

export interface Suite extends Identity {
  purpose: string
  boundary: string
  setup: string
  case_ids: string[]
}

export interface Procedure extends Identity {
  interface: string
  outcome: string
  replacements?: string[]
  setup: string
  cleanup: string
  steps: ProcedureStep[]
}

export interface ProcedureStep {
  case_id: string
  revision: number
  variant_id: string
  step_id: string
  before: string
  after: string
  bindings?: Record<string, string>
}

export interface CaseRecord extends Identity {
  suite_id: string
  obligation_ids?: string[]
  guarantee?: string
  basis?: string
  risk?: string
  failure_check?: string
  open_questions?: string[]
  actor?: string
  operation?: string
  boundary?: string
  real_components?: string[]
  replacements?: string[]
  exclusions?: string[]
  method?: string
  method_version?: number
  implementation?: string
  implementation_version?: number
  parameters?: Values
  setup?: string
  prerequisites?: string[]
  resources?: string[]
  fixtures?: Record<string, string>
  rules?: Record<string, string>
  variants?: Variant[]
  steps?: Step[]
  cleanup?: string
}

export interface Variant {
  id: string
  inputs?: Values
  expected?: Values
  setup?: string
  required?: boolean
}

export interface Step {
  id: string
  action: string
  actor?: string
  operation?: string
  inputs?: string[]
  captures?: string[]
  after?: string
  timeout_ms?: number
  control?: '' | 'pause' | 'resume'
  cleanup?: boolean
  checks?: Check[]
}

export interface Check {
  id: string
  observed: string
  comparison: string
  expected?: Value
  evidence: string
  prohibited?: string
  required?: boolean
  manual_by?: string
  unit?: string
  tolerance?: number
}

export interface ResolvedCase {
  case_id: string
  revision: number
  variant: Variant
  steps: Step[]
  unresolved: string[]
}

export interface Diagnostic {
  path: string
  message: string
  blocking: boolean
}

export type Asset = Suite | Procedure | CaseRecord
