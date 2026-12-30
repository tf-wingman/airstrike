import { useMemo, useState } from 'react'
import { Grid2X2, MessageSquare, Plus } from 'lucide-react'
import type { SpecMatrix } from '../../generated'
import { HistoryControl } from '../../shell/HistoryControl'
import { Button, Empty, Notice, PageHeader, Status, humanize, shortId, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRun } from '../execution/run-data'
import { scopeLabel } from '../execution/summary'
import { count } from '../resources/shared'
import { blankEntries, newBehavior, sections } from './declarations'
import { MatrixGrid } from './Grid'
import { useMatrixDrafts } from './drafts'
import { Inspector } from './Inspector'
import { MatrixEditor } from './MatrixEditor'
import { SpecPage, matrixLink, resolveMatrix } from './SpecPage'
import { attachResults, summarize, type Selection } from './projection'
import { readLink, ScopeButton, usePreview } from './Scope'
import { RuleEditor, type RuleEdit } from './RuleEditor'
import { Rules, ruleHints } from './Rules'
import './matrix.css'

const tabs = ['matrix', 'actions', 'behaviors', 'dimensions', 'exclusions'] as const
type Tab = (typeof tabs)[number]

export function MatrixPage() {
  const { snapshot, route, navigate, latestRun, revision, notice, target } = useWorkspace()
  const drafts = useMatrixDrafts(target.id)
  const history = useRun(route.id)
  const [editor, setEditor] = useState<{ matrix?: SpecMatrix }>()
  const link = useMemo(() => readLink(route.sub), [route.sub])
  // A direct specification link always stays editable. Only the bare landing
  // page can open results automatically, and only for the current revision.
  const latest =
    !drafts.latest &&
    !route.id &&
    !route.sub &&
    latestRun?.plan.revision === revision &&
    snapshot.definition.matrices?.length
      ? latestRun
      : undefined
  const run = history.run ?? latest
  const definition = run?.plan.definition ?? (!route.id ? snapshot.definition : undefined)
  const pending =
    !route.id && (link?.matrix ? drafts.get(link.matrix) : !route.sub ? drafts.latest : undefined)
  const item =
    (pending && pending.base) ||
    (definition && link && !link.scope && !link.selection?.view
      ? resolveMatrix(definition, link.matrix, link.selection, run)
      : undefined)
  const rules = route.sub === '@rules'
  const create = () => setEditor({})
  return (
    <>
      {item && !rules ? (
        <SpecPage
          key={JSON.stringify([item.key, run?.id])}
          matrix={item}
          draft={run ? undefined : drafts.get(item.key)}
          setDraft={(draft) => drafts.update(item.key, draft)}
          run={run}
          selection={link?.selection}
          stale={history.stale}
          editMatrix={(matrix) => setEditor({ matrix })}
        />
      ) : definition && link?.matrix ? (
        <Empty
          title="Matrix not found"
          description="This revision does not contain that matrix."
          action={
            <>
              {route.id && snapshot.definition.matrices?.some((m) => m.key === link.matrix) && (
                <Button onClick={() => navigate('matrix', undefined, matrixLink(link.matrix!))}>
                  View current specification
                </Button>
              )}
              <Button onClick={() => navigate('matrix', route.id)}>Show matrices</Button>
            </>
          }
        />
      ) : (
        <RuleCatalog history={history} createMatrix={create} rules={rules} />
      )}
      {editor && (
        <MatrixEditor
          matrix={editor.matrix}
          onClose={() => setEditor(undefined)}
          onSaved={(key) => {
            setEditor(undefined)
            notice(key ? 'Matrix saved.' : 'Matrix retired.')
            navigate('matrix', undefined, key ? matrixLink(key) : undefined)
          }}
        />
      )}
    </>
  )
}

function RuleCatalog({
  history,
  createMatrix,
  rules,
}: {
  history: ReturnType<typeof useRun>
  createMatrix: () => void
  rules: boolean
}) {
  const { snapshot, revision, route, canWrite, runs, navigate, ask, notice, stale } = useWorkspace()
  const [tab, setTab] = useState<Tab>('matrix')
  const [edit, setEdit] = useState<RuleEdit>()
  const frozen = !!route.id
  const { run } = history
  const definition = frozen ? run?.plan.definition : snapshot.definition
  const link = useMemo(() => readLink(rules ? undefined : route.sub), [route.sub, rules])
  const selection = link?.selection
  const scope = !frozen ? link?.scope : undefined
  const preview = usePreview(!rules && !frozen && !!link && !!definition?.actions.length, { scope })
  const plan = frozen ? run?.plan : preview.plan
  const error = frozen ? history.error : preview.error
  const facts = useMemo(
    () => attachResults(plan?.obligations ?? [], run?.assessment.cells),
    [plan, run],
  )
  const summary = useMemo(() => summarize(facts, frozen), [facts, frozen])
  const editable = !frozen && canWrite
  const latest = runs[0]
  const activeTab = selection ? 'matrix' : rules && tab === 'matrix' ? 'actions' : tab
  const hasAction = !!definition?.actions.length
  const next =
    activeTab === 'matrix'
      ? hasAction && !definition?.behaviors.length
        ? 'behaviors'
        : 'actions'
      : activeTab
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
    navigate('matrix', route.id, JSON.stringify({ ...selection, scope }))
  }
  function closeSelection() {
    navigate('matrix', route.id, scope ? JSON.stringify({ scope }) : undefined)
  }
  if (!link || (frozen && link.scope))
    return (
      <Empty
        title="Invalid matrix link"
        action={<Button onClick={() => navigate('matrix', route.id)}>Reset view</Button>}
      />
    )
  const showAdd =
    definition &&
    (activeTab === 'matrix' ? !!definition.actions.length : !!definition[activeTab].length)
  const source = run
    ? `Frozen revision ${run.plan.revision} · ${scopeLabel(run.plan.scope)}`
    : frozen
      ? 'Frozen run'
      : 'Working revision ' + revision + (scope && plan ? ' · ' + scopeLabel(plan.scope) : '')
  const reason = stale
    ? 'Reconnect to edit this matrix.'
    : !canWrite
      ? 'Editing requires operator access on an active target.'
      : ''
  const blocked = next === 'behaviors' && !hasAction ? 'Add an operation first.' : reason
  return (
    <>
      <PageHeader
        title={rules ? 'Shared rules' : 'Spec Matrices'}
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
                  <option value={route.id}>
                    Run {shortId(route.id)}
                    {run && ' · ' + timestamp(run.created_at)}
                  </option>
                )}
                {runs.map((item) => (
                  <option key={item.id} value={item.id}>
                    Run {shortId(item.id)} · {timestamp(item.created_at)}
                  </option>
                ))}
              </select>
            )}
            <HistoryControl />
            {frozen ? (
              <Button onClick={() => navigate('runs', route.id)}>Open run</Button>
            ) : (
              <>
                {activeTab === 'matrix' && !!definition?.actions.length && (
                  <ScopeButton scope={scope} />
                )}
                {!rules && editable && (
                  <Button icon={Plus} disabled={stale} variant="primary" onClick={createMatrix}>
                    New matrix
                  </Button>
                )}
                {latest && !rules && (
                  <Button onClick={() => navigate('matrix', latest.id)}>Latest run</Button>
                )}
                {showAdd && (
                  <Button
                    variant={rules ? 'primary' : 'default'}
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
                  if (rules && item === 'matrix') return navigate('matrix')
                  setTab(item)
                  if (selection) closeSelection()
                }}
              >
                {item === 'matrix' ? 'Matrix' : humanize(sections[item] + 's')}{' '}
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
                title={`No ${sections[activeTab]}s yet`}
                description={ruleHints[activeTab]}
                action={
                  editable && (
                    <Button
                      onClick={() =>
                        create(activeTab === 'behaviors' && !hasAction ? 'actions' : activeTab)
                      }
                      icon={Plus}
                    >
                      Add{' '}
                      {activeTab === 'behaviors' && !hasAction
                        ? sections.actions
                        : sections[activeTab]}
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
                  {!frozen &&
                    ' Narrow the matrix scope here. For a run, choose filters or one configuration slice in Start run.'}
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
              {!definition.actions.length ? (
                <Empty
                  icon={Grid2X2}
                  title="Create the first Spec Matrix"
                  description="Choose a workflow, add parameters and operations, then tick what each configuration should cover."
                  action={
                    editable && (
                      <>
                        <Button icon={Plus} onClick={() => create('actions')}>
                          Add operation
                        </Button>
                        <Button
                          icon={MessageSquare}
                          onClick={() => ask('Spec Matrices · Working revision ' + revision)}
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
                  description="Review the filters for expected behaviors, parameters and exclusions in this revision."
                />
              ) : (
                <MatrixGrid
                  key={route.id ?? 'working'}
                  definition={definition}
                  facts={facts}
                  initial={selection?.view}
                  frozen={frozen}
                  inspect={inspect}
                />
              )}
              {plan && selection && !edit && (
                <Inspector
                  key={route.sub}
                  selection={selection}
                  plan={plan}
                  run={run}
                  facts={facts}
                  close={closeSelection}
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
                if (!item && selection) closeSelection()
                setEdit(undefined)
              }}
            />
          )}
        </div>
      )}
    </>
  )
}
