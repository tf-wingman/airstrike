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

export interface Binding {
  profile_id: string
  case_id: string
  revision: number
  variant_id: string
  native_id: string
  check_ids: string[]
}

export interface RunProfile {
  schema_version: number
  id: string
  runner: 'pytest' | 'cargo' | 'playwright'
  timeout_secs: number
  args: string[]
  env: Record<string, string>
  targets: string[]
  resources: string[]
  prerequisites: string[]
  depends_on: string[]
  retries: number
}

export interface Tree {
  head: string
  revision: string
  suites: Suite[]
  cases: CaseRecord[]
  procedures: Procedure[]
  journeys?: CaseRecord[]
  journey_sources?: Record<string, string>
  verified_obligations?: Record<string, string[]>
  link_issues?: Record<string, string>
  profiles: RunProfile[]
  bindings: Binding[]
  accepted: Record<string, number>
  diagnostics: Record<string, Diagnostic[]>
  files: string[]
  issues?: string[]
}

export interface CaseResult {
  case_id: string
  revision: number
  matches_design: boolean
  variant_id: string
  target: string
  outcome: string
  test_revision: string
  run_id: string
  created_at: string
  attempt: number
}

export function suiteCases(suite: Suite, cases: CaseRecord[]) {
  const members = new Set(suite.case_ids)
  return cases.filter(c => c.suite_id === suite.id || members.has(c.id))
}

export function isAccepted(record: CaseRecord, tree: Tree) {
  return tree.accepted[record.id] === record.revision
}

export function linkIssue(record: CaseRecord, tree: Tree) {
  return tree.link_issues && Object.hasOwn(tree.link_issues, record.id) ? tree.link_issues[record.id] : ''
}

// Generated Cargo and Playwright IDs name a test, not its source file.
export function sourcePath(files: Set<string>, native: string, profile?: Pick<RunProfile, 'id' | 'runner'>) {
  const named = native.split(':', 1)[0]
  if (named.startsWith('tests/') && files.has(named)) return named
  if (!profile?.id.startsWith('case_') || !files.has('bindings/' + profile.id + '.json')) return
  const name = profile.runner === 'cargo' ? 'lib.rs' : profile.runner === 'playwright' ? 'case.spec.js' : ''
  const path = 'tests/' + profile.id + '/' + name
  return name && files.has(path) ? path : undefined
}

export function implementation(record: CaseRecord, tree: Tree) {
  const checks = record.steps?.flatMap(step => step.checks ?? []) ?? []
  const assignedToPeople = (c: Check) => Boolean(c.manual_by) || record.implementation === 'manual' ||
    c.comparison === 'manual' || c.comparison === 'judgment'
  const manual = checks.filter(assignedToPeople)
  const automated = checks.filter(c => !assignedToPeople(c))
  const bindings = tree.bindings.filter(b => b.case_id === record.id && b.revision === record.revision)
  const profiles = new Set(tree.profiles.map(p => p.id))
  const variants = (record.variants ?? []).map(v => {
    const matches = bindings.filter(b => b.variant_id === v.id)
    const mapped = new Set(matches.filter(b => profiles.has(b.profile_id)).flatMap(b => b.check_ids))
    return { id: v.id, matches, missing: automated.filter(c => !mapped.has(c.id)) }
  })
  const total = automated.length * variants.length
  const linked = total - variants.reduce((sum, v) => sum + v.missing.length, 0)
  return { variants, linked, total, manual }
}
