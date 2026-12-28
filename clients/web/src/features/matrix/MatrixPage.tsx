import { useEffect, useMemo, useState } from 'react'
import { Grid2X2, MessageSquare, Plus } from 'lucide-react'
import type { Plan } from '../../generated'
import {
  Button,
  Empty,
  Notice,
  PageHeader,
  Status,
  errorMessage,
  humanize,
  shortId,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRun } from '../execution/run-data'
import { scopeLabel } from '../execution/summary'
import { count } from '../resources/shared'
import { blankEntries, newBehavior, sections } from './declarations'
import { MatrixGrid } from './Grid'
import { Inspector } from './Inspector'
import { attachResults, readSelection, summarize, type Selection } from './projection'
import { RuleEditor, type RuleEdit } from './RuleEditor'
import { Rules, ruleHints } from './Rules'
import './matrix.css'

const tabs = ['matrix', 'actions', 'behaviors', 'dimensions', 'exclusions'] as const
type Tab = (typeof tabs)[number]

function usePreview(enabled: boolean) {
  const { api, target, revision } = useWorkspace()
  const [retry, setRetry] = useState(0)
  const [result, setResult] = useState<{
    target: string
    revision: number
    plan?: Plan
    error?: string
  }>()
  useEffect(() => {
    if (!enabled) return
    const controller = new AbortController()
    const current = { target: target.id, revision }
    async function read() {
      try {
        const plan = await api.preview(
          {
            campaign: '',
            host: '',
            cases: [],
            behaviors: [],
            when: {},
            policy: 'exhaustive',
            seed: 0,
          },
          controller.signal,
        )
        if (plan.target_id !== target.id || plan.revision !== revision)
          throw new Error('This target changed. Refresh to inspect the latest matrix.')
        if (!controller.signal.aborted) setResult({ ...current, plan })
      } catch (error) {
        if (!controller.signal.aborted) setResult({ ...current, error: errorMessage(error) })
      }
    }
    void read()
    return () => controller.abort()
  }, [api, target.id, revision, enabled, retry])
  const current =
    enabled && result?.target === target.id && result.revision === revision ? result : undefined
  return {
    plan: current?.plan,
    error: current?.error,
    reload: () => {
      setResult(undefined)
      setRetry((n) => n + 1)
    },
  }
}

export function MatrixPage() {
  const { snapshot, revision, route, canWrite, runs, navigate, ask, notice, stale } = useWorkspace()
  const [tab, setTab] = useState<Tab>('matrix')
  const [edit, setEdit] = useState<RuleEdit>()
  const frozen = !!route.id
  const history = useRun(route.id)
  const { run } = history
  const definition = frozen ? run?.plan.definition : snapshot.definition
  const preview = usePreview(!frozen && !!definition?.behaviors.length)
  const plan = frozen ? run?.plan : preview.plan
  const error = frozen ? history.error : preview.error
  const facts = useMemo(
    () => attachResults(plan?.obligations ?? [], run?.assessment.cells),
    [plan, run],
  )
  const summary = useMemo(() => summarize(facts, frozen), [facts, frozen])
  const editable = !frozen && canWrite
  const latest = runs[0]
  const activeTab = route.sub ? 'matrix' : tab
  const hasAction = !!definition?.actions.length
  const next = activeTab === 'matrix' ? 'actions' : activeTab
  function create(section: RuleEdit['section']) {
    if (section === 'behaviors') {
      const action = definition?.actions.length === 1 ? definition.actions[0].key : ''
      setEdit({ section, value: newBehavior(action), creating: true })
    } else if (section === 'dimensions')
      setEdit({ section, value: blankEntries.dimensions, creating: true })
    else if (section === 'actions')
      setEdit({ section, value: blankEntries.actions, creating: true })
    else setEdit({ section, value: blankEntries.exclusions, creating: true })
  }
  function inspect(selection: Selection) {
    navigate('matrix', route.id, JSON.stringify(selection))
  }
  const showAdd =
    definition &&
    (activeTab === 'matrix' ? !!definition.behaviors.length : !!definition[activeTab].length)
  const source = run
    ? `Frozen revision ${run.plan.revision} · ${scopeLabel(run.plan.scope)}`
    : frozen
      ? 'Frozen run'
      : 'Working revision ' + revision
  const reason = stale
    ? 'Reconnect to edit this matrix.'
    : !canWrite
      ? 'Editing requires operator access on an active target.'
      : ''
  const blocked = next === 'behaviors' && !hasAction ? 'Add an action first.' : reason
  return (
    <>
      <PageHeader
        title="Action matrix"
        description={
          <span className="toolbar">
            {source}
            {run && <Status status={run.status} />}
            {plan && !!facts.length && <span>· {summary.breakdown}</span>}
          </span>
        }
        actions={
          <>
            {(runs.length > 0 || frozen) && (
              <select
                className="matrix-source"
                aria-label="Matrix revision"
                value={route.id ?? ''}
                onChange={(e) => navigate('matrix', e.target.value || undefined)}
              >
                <option value="">Working revision {revision}</option>
                {route.id && !runs.some((item) => item.id === route.id) && (
                  <option value={route.id}>Run {shortId(route.id)}</option>
                )}
                {runs.map((item) => (
                  <option key={item.id} value={item.id}>
                    Run {shortId(item.id)} · {timestamp(item.created_at)}
                  </option>
                ))}
              </select>
            )}
            {frozen ? (
              <Button onClick={() => navigate('runs', route.id)}>Open run</Button>
            ) : (
              <>
                {latest && (
                  <Button onClick={() => navigate('matrix', latest.id)}>Latest run</Button>
                )}
                {showAdd && (
                  <Button
                    variant="primary"
                    icon={Plus}
                    disabled={!!blocked}
                    title={blocked || undefined}
                    onClick={() => create(next)}
                  >
                    Add {sections[next]}
                  </Button>
                )}
              </>
            )}
          </>
        }
      />
      {!definition ? (
        error ? (
          <Notice tone="danger">
            {error}{' '}
            <Button small onClick={history.reload}>
              Try again
            </Button>
          </Notice>
        ) : (
          <p role="status">Loading the frozen matrix…</p>
        )
      ) : (
        <div className="stack matrix-view">
          <nav className="matrix-tabs" aria-label="Matrix views">
            {tabs.map((item) => (
              <button
                type="button"
                key={item}
                aria-pressed={item === activeTab}
                onClick={() => {
                  setTab(item)
                  if (route.sub) navigate('matrix', route.id)
                }}
              >
                {humanize(item)}{' '}
                {item !== 'matrix' && (
                  <span className="inventory-count">{definition[item].length}</span>
                )}
              </button>
            ))}
          </nav>
          {!frozen && reason && <p className="small-text muted">{reason}</p>}
          {activeTab !== 'matrix' ? (
            definition[activeTab].length ? (
              <Rules
                key={activeTab}
                section={activeTab}
                definition={definition}
                editable={editable}
                edit={setEdit}
                inspect={inspect}
              />
            ) : (
              <Empty
                title={`No ${activeTab} yet`}
                description={ruleHints[activeTab]}
                action={
                  editable && (
                    <Button
                      onClick={() =>
                        create(activeTab === 'behaviors' && !hasAction ? 'actions' : activeTab)
                      }
                      icon={Plus}
                    >
                      Add {activeTab === 'behaviors' && !hasAction ? 'action' : sections[activeTab]}
                    </Button>
                  )
                }
              />
            )
          ) : (
            <>
              {error && (
                <Notice tone="danger">
                  {error}{' '}
                  <Button small onClick={frozen ? history.reload : preview.reload}>
                    Try again
                  </Button>
                </Notice>
              )}
              {frozen && run && history.stale && (
                <Notice tone="warning">
                  Showing the last available result. Live updates are pending.
                </Notice>
              )}
              {plan?.truncated && (
                <Notice tone="warning">
                  Partial matrix. Counts cover only the planning records returned.
                </Notice>
              )}
              {!!plan?.warnings.length && (
                <details>
                  <summary className="muted">
                    {count(plan.warnings.length, 'planning warning')}
                  </summary>
                  <ul>
                    {plan.warnings.map((warning, i) => (
                      <li key={i}>{warning}</li>
                    ))}
                  </ul>
                </details>
              )}
              {!definition.behaviors.length ? (
                <Empty
                  icon={Grid2X2}
                  title={hasAction ? 'Define an observable behavior' : 'Define the first action'}
                  description={
                    hasAction
                      ? 'Each behavior names an outcome and the evidence needed to verify it.'
                      : 'Start with an operation the target supports, then define the behavior each test should verify.'
                  }
                  action={
                    editable && (
                      <>
                        <Button
                          variant="primary"
                          icon={Plus}
                          onClick={() => create(hasAction ? 'behaviors' : 'actions')}
                        >
                          Add {hasAction ? 'behavior' : 'action'}
                        </Button>
                        <Button
                          icon={MessageSquare}
                          onClick={() => ask('Action matrix · Working revision ' + revision)}
                        >
                          Ask in chat
                        </Button>
                      </>
                    )
                  }
                />
              ) : !plan ? (
                !error && <p role="status">Resolving the working matrix…</p>
              ) : !facts.length ? (
                <Empty
                  title="No obligations in scope"
                  description="Check the behavior filters, dimensions and exclusions for this revision."
                />
              ) : (
                <MatrixGrid
                  key={route.id ?? 'working'}
                  definition={definition}
                  facts={facts}
                  frozen={frozen}
                  inspect={inspect}
                />
              )}
              {plan && route.sub && !edit && (
                <Inspector
                  key={route.sub}
                  selection={readSelection(route.sub)}
                  plan={plan}
                  run={run}
                  facts={facts}
                  close={() => navigate('matrix', route.id)}
                  edit={setEdit}
                />
              )}
            </>
          )}
          {!frozen && edit && (
            <RuleEditor
              request={edit}
              onClose={() => setEdit(undefined)}
              onSaved={(item) => {
                notice(humanize(sections[edit.section]) + (item ? ' saved.' : ' removed.'))
                if (!item && route.sub) navigate('matrix')
                setEdit(undefined)
              }}
            />
          )}
        </div>
      )}
    </>
  )
}
