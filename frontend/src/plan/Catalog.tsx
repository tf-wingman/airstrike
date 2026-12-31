import { JsonLiteral } from '../theme/JsonLiteral'
import { Facts, list, Records, type Review } from './Records'

interface Entry {
  id: string
  title: string
  version: number
}

interface Question extends Entry {
  trigger: string
  question: string
  evidence: string
  fields: string[]
  stop: string
}

interface Method extends Entry {
  applicability: string
  instructions: string
  required: string[]
  example: Record<string, unknown>
}

interface Implementation extends Entry {
  boundaries: string[]
  methods: string[]
  observations: string[]
  tools: string
  fixtures: string
  collection: string
  execution: string
  evidence: string
  cleanup: string
}

export interface CatalogData {
  version: number
  questions: Question[]
  methods: Method[]
  implementations: Implementation[]
}

export const catalogs = {
  methods: 'Testing methods',
  implementations: 'Implementation methods',
  questions: 'Product analysis questions',
}

export type CatalogKind = keyof typeof catalogs

interface Props {
  data: CatalogData
  kind: CatalogKind
  open: (kind: CatalogKind, id?: string) => void
  review: Review
}

export function Catalog({ data, kind, open, review }: Props) {
  function related(target: CatalogKind, entries: Entry[]) {
    if (!entries.length) return 'No supported combination'
    return <div className="row">
      {entries.map(entry => (
        <button key={entry.id} className="link" onClick={() => open(target, entry.id)}>{entry.title}</button>
      ))}
    </div>
  }

  const common = { review, name: catalogs[kind], id: (item: Entry) => item.id }
  return (
    <section className="stack">
      <div className="row">
        <select aria-label="Catalog" value={kind} onChange={event => open(event.target.value as CatalogKind)}>
          {Object.entries(catalogs).map(([id, title]) => <option value={id} key={id}>{title}</option>)}
        </select>
        <span className="muted">AirStrike catalog v{data.version}</span>
      </div>
      <p>These are the available choices. See Scope for the methods selected for this product.</p>
      {kind === 'methods' && (
        <Records<Method> {...common} rows={data.methods}
          title={item => item.title} summary={item => item.applicability}
          details={item => <Facts values={{
            Method: <code>{item.id} · v{item.version}</code>,
            'Use when': item.applicability,
            Instructions: item.instructions,
            'Required fields': item.required.length ? list(item.required) : 'No extra fields',
            Implementations: related('implementations', data.implementations.filter(impl => impl.methods.includes(item.id))),
            ...(Object.keys(item.example).length ? {
              'Example parameters': <JsonLiteral block>{JSON.stringify(item.example, null, 2)}</JsonLiteral>,
            } : {}),
          }} />} />
      )}
      {kind === 'implementations' && (
        <Records<Implementation> {...common} rows={data.implementations}
          title={item => item.title} summary={item => item.execution}
          details={item => <Facts values={{
            Implementation: <code>{item.id} · v{item.version}</code>,
            Boundaries: list(item.boundaries),
            Observations: list(item.observations),
            Tools: item.tools,
            Fixtures: item.fixtures,
            Collection: item.collection,
            Execution: item.execution,
            Evidence: item.evidence,
            Cleanup: item.cleanup,
            'Testing methods': related('methods', data.methods.filter(method => item.methods.includes(method.id))),
          }} />} />
      )}
      {kind === 'questions' && (
        <Records<Question> {...common} rows={data.questions}
          title={item => item.id + ' · ' + item.title} summary={item => item.question}
          details={item => <Facts values={{
            Trigger: item.trigger, Question: item.question, Evidence: item.evidence,
            'Answer fields': list(item.fields), 'Stop when': item.stop, Version: item.version,
          }} />} />
      )}
    </section>
  )
}
