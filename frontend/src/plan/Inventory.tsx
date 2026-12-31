import { useState } from 'react'
import type { CatalogKind } from './Catalog'
import { Facts, list, Records, type Review } from './Records'
import type { ScopeData } from './Scope'

interface Source {
  path: string
  line: number
  evidence: string
}

interface Surface extends Source {
  id: string
  name: string
  kind: string
  symbol: string
  aliases: string[]
  callers: string[]
}

interface Operation {
  id: string
  title: string
  area: string
  actor: string
  resource: string
  preconditions: string
  action: string
  expected: string
  prohibited: string
  observation: string
  risk: string
  basis: string
  configurations: string[]
  surface_ids: string[]
  evidence: string[]
  questions: string[]
}

interface Answer {
  question_id: string
  subject: string
  answer: string
  status: string
  evidence: string[]
  unresolved: string
}

interface ExistingTest extends Source {
  id: string
  native_id: string
  runner: string
  fixtures: string[]
  checks: string[]
  variants: string[]
  methods: string[]
  limits: string[]
}

interface ExistingSuite {
  path: string
  runner: string
  implementation: string
  owner: string
  executor: string
  status: string
  fixtures: string[]
  test_ids: string[]
  checks: string[]
  limits: string[]
}

export interface InventoryData {
  inventory: {
    files: { path: string; kind: string; language: string; bytes: number; lines: number; digest: string }[]
    surfaces: Surface[]
    symbols: { name: string; kind: string; path: string; line: number }[]
    gaps: { path: string; reason: string }[]
  } | null
  assessment: {
    source_revision: string
    summary: string
    operations: Operation[]
    answers: Answer[]
    gaps: string[]
  } | null
  existing: {
    source_revision: string
    repository: string
    access: string
    tests: ExistingTest[]
    companions: (Source & { reference: string; owner: string; access: string })[]
    suites: ExistingSuite[]
    gaps: string[]
  } | null
}

export const inventories = {
  operations: 'Product behavior',
  answers: 'Assessment answers',
  surfaces: 'Public interfaces',
  symbols: 'Implementation symbols',
  files: 'Source files',
  upstream: 'Existing suites',
  tests: 'Existing tests',
  companions: 'Companion repositories',
}

export type InventoryKind = keyof typeof inventories

interface Props {
  data: InventoryData & { scope?: ScopeData | null }
  kind: InventoryKind
  open: (kind: InventoryKind | CatalogKind | 'scope', id?: string) => void
  review: Review
}

const location = (row: Pick<Source, 'path' | 'line'>) => `${row.path}:${row.line}`
export const answerId = (row: Pick<Answer, 'question_id' | 'subject'>) => row.question_id + '/' + row.subject

export function References({ ids, open }: { ids: string[]; open: (id: string) => void }) {
  const [limit, setLimit] = useState(8)
  if (!ids.length) return 'None recorded'
  return (
    <div className="row">
      {ids.slice(0, limit).map(id => (
        <button key={id} className="link" onClick={() => open(id)}>{id}</button>
      ))}
      {ids.length > limit && <button className="small" onClick={() => setLimit(limit + 30)}>
        Show more ({ids.length - limit} left)
      </button>}
    </div>
  )
}

export function Inventory({ kind, data, open, review }: Props) {
  const { inventory, assessment, existing, scope } = data
  const common = { name: inventories[kind], review }
  const upstream = kind === 'tests' || kind === 'companions' || kind === 'upstream'
  const source = upstream ? existing : assessment
  const available = upstream ? existing : ['surfaces', 'symbols', 'files'].includes(kind) ? inventory : assessment

  return (
    <section className="stack">
      <div className="row">
        <select aria-label="Inventory" value={kind} onChange={event => open(event.target.value as InventoryKind)}>
          {Object.entries(inventories).map(([id, title]) => <option value={id} key={id}>{title}</option>)}
        </select>
        {source?.source_revision && <span className="muted">Source <code title={source.source_revision}>
          {source.source_revision.slice(0, 12)}</code></span>}
      </div>
      {!available && <p className="notice">No inventory saved at this revision.</p>}
      {kind === 'operations' && assessment && (
        <>
          {assessment.summary && <p>{assessment.summary}</p>}
          <Records {...common} rows={assessment.operations} id={row => row.id} title={row => row.title}
            category={row => row.area} groupLabel="areas" summary={row => row.expected}
            details={row => <Facts values={{
              Operation: <code>{row.id}</code>, Basis: row.basis, Actor: row.actor, Resource: row.resource,
              Configurations: list(row.configurations), Preconditions: row.preconditions, Action: row.action,
              Expected: row.expected, Prohibited: row.prohibited, Observation: row.observation, Risk: row.risk,
              Evidence: list(row.evidence),
              Interfaces: <References ids={row.surface_ids} open={id => open('surfaces', id)} />,
              Questions: <References ids={row.questions} open={id => open('questions', id)} />,
              Answers: <References ids={assessment.answers.filter(answer =>
                answer.subject === row.id || answer.subject === row.area).map(answerId)} open={id => open('answers', id)} />,
              'Scope decisions': scope ? <References ids={scope.obligations.filter(item =>
                item.operation_id === row.id).map(item => item.id)} open={id => open('scope', id)} /> : 'Scope unavailable',
            }} />} />
        </>
      )}
      {kind === 'answers' && assessment && (
        <Records {...common} rows={assessment.answers} id={answerId}
          title={row => row.question_id + ' · ' + row.subject} category={row => row.status} groupLabel="statuses"
          summary={row => row.unresolved || row.answer}
          details={row => <Facts values={{
            Question: <button className="link" onClick={() => open('questions', row.question_id)}>{row.question_id}</button>,
            Subject: assessment.operations.some(item => item.id === row.subject)
              ? <button className="link" onClick={() => open('operations', row.subject)}>{row.subject}</button>
              : row.subject,
            Answer: row.answer || 'No answer recorded', Evidence: list(row.evidence),
            'Open choice': row.unresolved || 'None recorded',
          }} />} />
      )}
      {kind === 'surfaces' && inventory && (
        <>
          <p>Source records identify possible entry points. Runtime registration needs separate evidence.</p>
          <Records {...common} rows={inventory.surfaces} id={row => row.id}
            title={row => row.name} summary={location} category={row => row.kind}
            details={row => <Facts values={{
              ID: <code>{row.id}</code>, Symbol: row.symbol, Aliases: list(row.aliases),
              Callers: list(row.callers), Source: location(row), Evidence: <code>{row.evidence}</code>,
              Behavior: <References ids={assessment?.operations.filter(op => op.surface_ids.includes(row.id))
                .map(op => op.id) ?? []} open={id => open('operations', id)} />,
            }} />} />
        </>
      )}
      {kind === 'symbols' && inventory && (
        <Records {...common} rows={inventory.symbols} id={row => location(row) + '/' + row.kind + '/' + row.name}
          title={row => row.name} summary={location} category={row => row.kind}
          details={row => <Facts values={{ Source: location(row), Kind: row.kind, Name: row.name }} />} />
      )}
      {kind === 'files' && inventory && (
        <Records {...common} rows={inventory.files} id={row => row.path} title={row => row.path}
          summary={row => row.language} category={row => row.kind}
          details={row => <Facts values={{
            Lines: row.lines, Bytes: row.bytes.toLocaleString(), Digest: <code>{row.digest}</code>,
          }} />} />
      )}
      {upstream && existing && (
        <div>
          <p>Access · {existing.access} {existing.repository && <code>{existing.repository}</code>}</p>
          <p className="muted">{existing.access === 'source'
            ? 'Source references show possible checks. Execution and results need independent evidence.'
            : 'Unavailable checks remain unknown. An empty list cannot establish that no tests exist.'}</p>
        </div>
      )}
      {kind === 'upstream' && existing && (
        <Records {...common} rows={existing.suites} id={row => row.runner + '/' + row.path}
          title={row => row.path} summary={row => row.runner} category={row => row.status} groupLabel="statuses"
          details={row => <Facts values={{
            Owner: row.owner, Executor: row.executor, Runner: row.runner, Implementation: row.implementation,
            Fixtures: list(row.fixtures), Checks: list(row.checks), Limits: list(row.limits),
            Tests: <References ids={row.test_ids} open={id => open('tests', id)} />,
          }} />} />
      )}
      {kind === 'tests' && existing && (
        <Records {...common} rows={existing.tests} id={row => row.id} title={row => row.native_id}
          summary={location} category={row => row.runner} groupLabel="runners"
          details={row => <Facts values={{
            ID: <code>{row.id}</code>, Source: location(row), Evidence: <code>{row.evidence}</code>,
            'Observed methods': list(row.methods), Fixtures: list(row.fixtures), Variants: list(row.variants),
            Checks: list(row.checks), Limits: list(row.limits),
            'Scope decisions': scope ? <References ids={scope.obligations.filter(item =>
              item.existing_tests.includes(row.id)).map(item => item.id)} open={id => open('scope', id)} /> : 'Scope unavailable',
          }} />} />
      )}
      {kind === 'companions' && existing && (
        <Records {...common} rows={existing.companions} id={row => location(row) + '/' + row.reference}
          title={row => row.reference} summary={location} category={row => row.access} groupLabel="access levels"
          details={row => <Facts values={{
            Owner: row.owner, Source: location(row), Evidence: <code>{row.evidence}</code>,
          }} />} />
      )}
    </section>
  )
}
