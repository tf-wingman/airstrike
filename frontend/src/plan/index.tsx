import { useEffect, useRef, useState } from 'react'
import { RefreshCw } from 'lucide-react'
import { useResource } from '../api'
import type { PageProps, Profile } from '../types'
import type { Tree } from '../suites/records'
import { Catalog, catalogs, type CatalogData, type CatalogKind } from './Catalog'
import { Inventory, inventories, type InventoryKind } from './Inventory'
import { Gaps, Maintenance, type PlanData } from './Review'
import { Scope } from './Scope'
import { WorkflowView, type Workflow } from './Workflow'

const sections = {
  assessment: 'Workflow',
  operations: 'Inventory',
  scope: 'Scope & budget',
  gaps: 'Gaps',
  maintenance: 'Maintenance',
  methods: 'Catalogs',
}

type View = keyof typeof sections | InventoryKind | CatalogKind

function resolveView(view: string, id?: string): View {
  if (Object.hasOwn(sections, view) || Object.hasOwn(inventories, view) || Object.hasOwn(catalogs, view)) {
    return view as View
  }
  if (id?.startsWith('obl_')) return 'scope'
  if (id?.startsWith('test_')) return 'tests'
  return id ? 'operations' : 'assessment'
}

function Failure({ error, reload }: { error: string | null; reload: () => void }) {
  if (!error) return null
  return <div className="error row" role="alert">
    <span>{error}</span><button className="small" onClick={reload}>Try again</button>
  </div>
}

export function Plan(props: PageProps) {
  const { product, params } = props
  const view = resolveView(params.view, params.object_id)
  return <PlanView {...props} key={[product.id, params.workflow, view].join('/')} view={view} />
}

function PlanView({ product, params, navigate, setContext, refreshKey, refresh, view }: PageProps & { view: View }) {
  const [filters, setFilters] = useState<Record<string, string>>({})
  const [dirty, setDirty] = useState(false)
  const [field, setField] = useState('')
  const [submitted, setSubmitted] = useState(false)
  const observed = useRef<string | undefined>(undefined)
  const tab = Object.hasOwn(catalogs, view) ? 'methods' : Object.hasOwn(inventories, view) ? 'operations' : view
  const root = `/api/projects/${product.id}`
  const workflow = tab === 'assessment'
  const liveScope = (tab === 'scope' || tab === 'gaps') && !params.revision && !params.workflow
  const history = useResource<Workflow[]>(workflow || liveScope ? root + '/workflows' : null, refreshKey)
  const latest = history.data?.[0]
  const flow = !workflow ? undefined : params.workflow ? history.data?.find(item => item.id === params.workflow) : latest
  const deciding = liveScope && latest?.stages.find(item => item.stage === 'scope')?.status
  const earlier = deciding && deciding !== 'completed' && deciding !== 'skipped'
  const profile = useResource<Profile>(workflow ? '/api/profile' : null, refreshKey)
  const catalog = useResource<CatalogData>(tab === 'methods' ? '/api/catalog' : null, refreshKey)
  const plan = useResource<PlanData>(workflow || tab === 'methods' ? null :
    root + '/plan' + (params.revision ? '?revision=' + encodeURIComponent(params.revision) : ''), refreshKey)
  const revision = plan.data?.revision ?? flow?.head ?? params.revision ?? product.head
  const tree = useResource<Tree>(plan.data && (tab === 'scope' || tab === 'gaps')
    ? root + '/tree?revision=' + encodeURIComponent(revision) : null, refreshKey)
  const matchingTree = tree.data?.revision === revision ? tree.data : undefined
  const { reload, loading } = history

  useEffect(() => {
    if (loading || latest?.status !== 'running' || history.error || (!workflow && !earlier)) return
    const timer = window.setTimeout(reload, workflow ? 2000 : 10000)
    return () => window.clearTimeout(timer)
  }, [loading, latest, history.error, reload, workflow, earlier])

  useEffect(() => {
    setSubmitted(false)
    if (!latest || observed.current === latest.head) return
    observed.current = latest.head
    if (latest.head !== product.head) refresh()
  }, [history.data, latest, product.head, refresh])

  useEffect(() => {
    setContext({
      revision, object_id: params.object_id ?? flow?.id, filters: { view, ...filters },
      focused_field: field || undefined, dirty,
    })
  }, [revision, params, flow?.id, filters, view, dirty, field, setContext])

  function open(next: View, id?: string, snapshot = params.revision || (next !== view && id ? revision : '')) {
    navigate('plan', {
      view: next,
      ...(id && { object_id: id }),
      ...(params.workflow && { workflow: params.workflow }),
      ...(next !== 'assessment' && snapshot && { revision: snapshot }),
    })
  }

  const review = { selected: params.object_id, select: (id?: string) => open(view, id), filters, setFilters }
  const openCase = (case_id: string, variant?: string) => navigate('suites', { case_id, revision, ...(variant && { variant }) })
  const reviewLinks = (case_id: string) => navigate('suites', { case_id, revision, action: 'links' })
  const resource = workflow ? history : tab === 'methods' ? catalog : plan
  const missing = !!params.workflow && history.data && !flow
  return (
    <div className="page plan-page" onFocusCapture={event => {
      const target = event.target
      setField(target.matches('input, select, textarea') ? target.getAttribute('aria-label') || 'Instructions' : '')
    }}>
      <header className="page-header">
        <div>
          <h1>Plan</h1>
          {workflow && flow && <p className="muted" role="status">Assessment · {flow.status} · Updated {new Date(flow.updated_at).toLocaleString()}</p>}
          {!workflow && revision && <p className="muted">Test revision <code title={revision}>{revision.slice(0, 12)}</code></p>}
        </div>
        <div className="actions">
          {workflow && history.data && (history.data.length > 1 || missing) ? (
            <select aria-label="Assessment history" value={flow?.id ?? ''}
              onChange={event => navigate('plan', event.target.value === latest?.id ? {} : { workflow: event.target.value })}>
              {missing && <option value="" disabled>Unavailable assessment</option>}
              {history.data.map((item, index) => <option key={item.id} value={item.id}>
                {index === 0 ? 'Latest · ' : ''}{new Date(item.created_at).toLocaleString()} · {item.status}
              </option>)}
            </select>
          ) : null}
          {params.revision && !workflow && <button onClick={() => navigate('plan', { view })}>View latest</button>}
          <button className="icon-button" onClick={() => { resource.reload(); if (workflow) refresh(); if (liveScope) history.reload() }}
            disabled={resource.loading} aria-label="Refresh plan" title="Refresh plan">
            <RefreshCw aria-hidden />
          </button>
        </div>
      </header>
      <nav className="tabs" aria-label="Plan sections">
        {Object.entries(sections).map(([key, title]) => (
          <button key={key} aria-current={tab === key ? 'page' : undefined}
            onClick={() => open(key as View, undefined, params.revision || (params.workflow ? flow?.head : undefined))}>
            {title}
          </button>
        ))}
      </nav>
      <div className="stack">
        {resource.loading && !resource.data && <p role="status">Loading plan…</p>}
        <Failure {...resource} />
        <Failure {...profile} />
        <Failure {...tree} />
        {liveScope && <Failure {...history} />}
        {earlier && plan.data?.scope && <div role="status" className="notice row">
          <span>These decisions use the previous scope and budget. The current assessment has no saved scope yet.</span>
          <button className="small" onClick={() => open('assessment')}>View workflow</button>
        </div>}
        {tree.data && !matchingTree && <p className="error" role="alert">The case inventory belongs to a different revision. Refresh the plan.</p>}
        {missing && <p role="alert" className="error">This assessment is unavailable.</p>}
        {workflow && history.data && !missing && (
          <WorkflowView product={product} flow={flow} profile={profile.data} navigate={navigate}
            readOnly={flow !== latest || !!history.error || submitted} onDirty={setDirty}
            open={(target, snapshot) => open(target, undefined, snapshot)}
            onSaved={() => { setSubmitted(true); refresh(); reload() }} />
        )}
        {catalog.data && <Catalog data={catalog.data} kind={view as CatalogKind} open={open} review={review} />}
        {tab === 'operations' && plan.data && <Inventory data={plan.data} kind={view as InventoryKind} open={open} review={review} />}
        {tab === 'scope' && plan.data && <Scope scope={plan.data.scope} tree={matchingTree}
          operations={plan.data.assessment?.operations} surfaces={plan.data.inventory?.surfaces}
          open={open} openCase={openCase} reviewLinks={reviewLinks} review={review} />}
        {tab === 'gaps' && plan.data && <Gaps data={plan.data} tree={matchingTree} open={open} openCase={openCase}
          reviewLinks={reviewLinks} openProcedure={procedure => navigate('suites', { procedure, revision })}
          onSearch={search => setFilters({ search })} />}
        {tab === 'maintenance' && plan.data && <Maintenance data={plan.data.maintenance}
          open={open} navigate={navigate} review={review} />}
      </div>
    </div>
  )
}
