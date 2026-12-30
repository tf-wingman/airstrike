import { useMemo, useState } from 'react'
import {
  ArrowUpRight,
  ChevronDown,
  ListChecks,
  Pencil,
  Play,
  Plus,
  Settings2,
  SquareCheck,
  Activity,
} from 'lucide-react'
import { ApiError } from '../../connection'
import type { CellIntent, Definition, Run, SpecMatrix } from '../../generated'
import { HistoryControl } from '../../shell/HistoryControl'
import { Button, Notice, errorMessage, shortId, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { scopeLabel } from '../execution/summary'
import { count, OriginLabel } from '../resources/shared'
import { useCaseLinks } from './useCaseLinks'
import { CellExpectation } from './CellExpectation'
import { updateEntries } from './declarations'
import type { MatrixDraft } from './drafts'
import { Inspector } from './Inspector'
import { resolveCell } from './links'
import { matrixEdits } from './product'
import { ProductConversion } from './ProductConversion'
import { useProductPage } from './ProductPages'
import { attachResults, type Selection } from './projection'
import { RuleEditor, type RuleEdit } from './RuleEditor'
import { usePreview } from './Scope'
import { changes, setIntent, type Area } from './sheet'
import { SpecGrid } from './SpecGrid'
import './spec-page.css'

export { resolveMatrix } from './links'
export const matrixLink = (key: string) => JSON.stringify({ matrix: key })

const compactDate = new Intl.DateTimeFormat(undefined, {
  month: 'short',
  day: 'numeric',
  hour: 'numeric',
  minute: '2-digit',
})
function runLabel(run: Pick<Run, 'id' | 'created_at'>) {
  const date = Date.parse(run.created_at)
  return Number.isFinite(date)
    ? compactDate.format(date) + ' · ' + shortId(run.id)
    : shortId(run.id)
}

function Decision({
  selection,
  matrix,
  definition,
  change,
}: {
  selection: Selection
  matrix: SpecMatrix
  definition: Definition
  change: (area: Area, intent?: CellIntent, individual?: boolean) => void
}) {
  const cell = resolveCell(definition, matrix, selection)
  if (!cell) return null
  const { index, column } = cell
  return (
    <label className="spec-decision">
      {column.startsWith('action:') ? 'Operation coverage' : 'Coverage'}
      <select
        value={matrix.variants[index].cells[column] ?? ''}
        onChange={(e) =>
          change(
            { rows: [index], columns: [column] },
            (e.target.value || undefined) as CellIntent | undefined,
            true,
          )
        }
      >
        <option value="required">Required</option>
        <option value="off">Unticked</option>
        <option value="">Undecided</option>
        <option value="not_applicable">Not applicable</option>
      </select>
    </label>
  )
}

export function SpecPage({
  matrix: item,
  draft,
  setDraft,
  run,
  selection,
  stale,
  editMatrix,
}: {
  matrix: SpecMatrix
  draft?: MatrixDraft
  setDraft: (draft?: MatrixDraft) => void
  run?: Run
  selection?: Selection
  stale: boolean
  editMatrix: (matrix?: SpecMatrix) => void
}) {
  const {
    snapshot,
    target,
    revision,
    runs,
    navigate,
    notice,
    canWrite,
    saveDefinition,
    refresh,
    api,
    route,
    launch,
  } = useWorkspace()
  const [edit, setEdit] = useState<RuleEdit>()
  const [converting, setConverting] = useState(false)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const definition = draft?.definition ?? run?.plan.definition ?? snapshot.definition
  const matrices = definition.matrices ?? []
  const saved = matrices.find((m) => m.key === item.key) ?? item
  const navigation = useProductPage(
    saved,
    definition,
    draft?.revision ?? run?.plan.revision ?? revision,
    selection,
    draft?.base,
    run?.plan.scope.matrix === item.key
      ? run.plan.obligations.find((o) => o.disposition === 'selected')?.config
      : undefined,
  )
  const base = draft?.base ?? navigation?.view ?? saved
  const matrix = draft?.next ?? base
  const delta = changes(base, matrix)
  const edits = draft && saved.product ? matrixEdits(base, matrix, draft.expectations) : []
  const changed = saved.product ? edits.length : delta.changed
  const currentItem = snapshot.definition.matrices?.find((m) => m.key === matrix.key)
  const conflict = !!draft && draft.revision !== revision
  const disabled = busy || conflict || !canWrite || stale
  const canLaunch = !disabled && !draft && !run
  const preview = usePreview(!run && !conflict, { matrix: matrix.key })
  const plan = run?.plan ?? preview.plan
  const hasRequired = saved.product
    ? (navigation?.page?.matrix_totals?.required ?? plan?.obligations.length ?? 0) > 0
    : saved.variants.some(({ cells }) => Object.values(cells).includes('required'))
  const facts = useMemo(
    () =>
      plan?.scope.matrix && plan.scope.matrix !== matrix.key
        ? []
        : attachResults(plan?.obligations ?? [], run?.assessment.cells),
    [plan, run, matrix.key],
  )
  const {
    lookup,
    loading: linking,
    error: linkError,
  } = useCaseLinks(snapshot.definition, revision, matrix.key)
  const cases = useMemo(
    () => snapshot.definition.cases.filter((test) => lookup(test, { matrix: matrix.key }).length),
    [lookup, snapshot.definition, matrix.key],
  )
  const latest = runs[0]
  const show = (key?: string, id?: string) =>
    navigate('matrix', id, key ? matrixLink(key) : undefined)
  const working = () => show(currentItem?.key)
  const inspect = (next: Selection) =>
    navigate('matrix', run?.id, JSON.stringify({ ...next, matrix: matrix.key }))
  const chooseRun = (id: string) => navigate('matrix', id, matrixLink(matrix.key))

  function change(area: Area, intent?: CellIntent, individual = false) {
    if (disabled || run || (navigation && !navigation.view)) return
    try {
      const next = setIntent(matrix, area, intent, individual)
      setFailure('')
      setDraft(
        changes(base, next).changed || draft?.expectations?.length
          ? { base, next, revision, definition, expectations: draft?.expectations }
          : undefined,
      )
    } catch (error) {
      setFailure(errorMessage(error))
    }
  }
  async function save() {
    if (!draft || disabled || run) return
    setFailure('')
    setBusy(true)
    try {
      const reason =
        'Update ' +
        matrix.key +
        ' · ' +
        count(changed, 'cell') +
        ' changed · ' +
        delta.added +
        ' ticked · ' +
        delta.removed +
        ' unticked'
      if (saved.product) {
        await api.saveMatrixCells({
          revision: draft.revision,
          reason,
          edits,
        })
        await refresh()
      } else {
        const next = updateEntries(matrices, matrix.key, draft.next)
        await saveDefinition({ ...definition, matrices: next }, reason, draft.revision)
      }
      setDraft(undefined)
      notice(count(changed, 'decision') + ' saved.')
    } catch (error) {
      if (
        saved.product &&
        error instanceof ApiError &&
        (error.status === 409 || error.status === 403 || !error.status)
      )
        void refresh()
      setFailure(errorMessage(error))
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="spec-page">
      <header className="page-header">
        <div>
          <div className="spec-title">
            <h1>{matrix.name || matrix.key}</h1>
            <span className="spec-choices">
              {count(matrices.length, 'matrix', 'matrices')} <ChevronDown aria-hidden size={15} />
            </span>
            <select
              disabled={!!draft}
              aria-label="Spec matrix"
              value={matrix.key}
              onChange={(e) => show(e.target.value, run?.id)}
            >
              {matrices.map((m) => (
                <option key={m.key} value={m.key}>
                  {m.name || m.key} ·{' '}
                  {m.product ? 'All combinations' : count(m.variants.length, 'configuration')}
                </option>
              ))}
            </select>
          </div>
          <div className="page-description">
            {matrix.description}
            <OriginLabel origin={matrix.origin} />
          </div>
        </div>
        <div className="toolbar">
          {currentItem && (
            <Button
              variant="quiet"
              disabled={!!draft}
              icon={ListChecks}
              title="Test cases in the working specification"
              onClick={() => navigate('cases', undefined, matrixLink(matrix.key))}
            >
              {run && run.plan.revision !== revision
                ? 'Current cases'
                : linking || linkError
                  ? 'Test cases'
                  : count(cases.length, 'test case')}
            </Button>
          )}
          {canWrite && (
            <Button icon={Plus} disabled={!!draft || stale} onClick={() => editMatrix()}>
              New matrix
            </Button>
          )}
          {canWrite && !run && (
            <Button
              icon={Play}
              disabled={!canLaunch || !hasRequired}
              title={
                draft
                  ? 'Save changes before running'
                  : 'Preview all ticked rows, including those outside the current filters'
              }
              onClick={() => launch({ matrix_id: matrix.key })}
            >
              Run matrix
            </Button>
          )}
        </div>
      </header>
      <div className="spec-tools">
        <div className="spec-modes" role="group" aria-label="Matrix view">
          <button type="button" aria-pressed={!run} disabled={!currentItem} onClick={working}>
            <SquareCheck size={16} aria-hidden />
            Specification
          </button>
          <button
            type="button"
            aria-pressed={!!run}
            disabled={!run && (!latest || !!draft)}
            onClick={() => !run && chooseRun(latest.id)}
          >
            <Activity size={16} aria-hidden />
            Execution
          </button>
        </div>
        {run ? (
          <div className="toolbar">
            <span className="spec-source">
              {scopeLabel(run.plan.scope)} · Rev {run.plan.revision}
            </span>
            <select
              className="matrix-source"
              aria-label="Matrix revision"
              title={'Run ' + run.id + ' · ' + timestamp(run.created_at)}
              value={run.id}
              onChange={(e) => chooseRun(e.target.value)}
            >
              {!runs.some((item) => item.id === run.id) && (
                <option value={run.id}>{runLabel(run)}</option>
              )}
              {runs.map((item) => (
                <option key={item.id} value={item.id}>
                  {runLabel(item)}
                </option>
              ))}
            </select>
            <HistoryControl />
            <Button icon={ArrowUpRight} onClick={() => navigate('runs', run.id)}>
              Open run
            </Button>
          </div>
        ) : draft ? (
          <div className="toolbar">
            <span className="spec-source" role="status">
              {count(changed, 'change')} · {delta.added} ticked · {delta.removed} unticked
            </span>
            <Button
              disabled={busy}
              onClick={() => {
                setFailure('')
                setDraft(undefined)
              }}
            >
              Discard
            </Button>
            <Button variant="primary" disabled={disabled} busy={busy} onClick={save}>
              Save changes
            </Button>
          </div>
        ) : (
          <div className="toolbar">
            <span className="spec-source">Working revision {revision}</span>
            <Button
              variant="quiet"
              icon={Settings2}
              onClick={() => navigate('matrix', undefined, '@rules')}
            >
              Shared rules
            </Button>
            {canWrite && !saved.product && (
              <Button disabled={disabled} onClick={() => setConverting(true)}>
                Use all combinations
              </Button>
            )}
            {canWrite && (
              <Button icon={Pencil} disabled={disabled} onClick={() => editMatrix(saved)}>
                Edit matrix
              </Button>
            )}
          </div>
        )}
      </div>
      {converting && <ProductConversion matrix={saved} close={() => setConverting(false)} />}
      {failure && <Notice tone="danger">{failure}</Notice>}
      {conflict && !busy && (
        <Notice tone="warning">
          The Target changed after revision {draft.revision}. Your draft is still visible. Discard
          it to load the new revision before editing.
        </Notice>
      )}
      {stale && (
        <Notice tone="warning">Showing the last available data. Reconnect to see updates.</Notice>
      )}
      {preview.error && (
        <Notice tone="danger">
          {preview.error}{' '}
          <Button small onClick={preview.reload}>
            Try again
          </Button>
        </Notice>
      )}
      {plan?.truncated && (
        <Notice tone="warning">
          The plan is partial. Only requirements included in the plan can show evidence.
        </Notice>
      )}
      <SpecGrid
        navigation={navigation}
        expectations={draft?.expectations}
        launchRow={canLaunch ? (variant) => launch({ matrix_id: matrix.key, variant }) : undefined}
        showSpecification={run && currentItem ? working : undefined}
        matrix={matrix}
        base={base}
        definition={definition}
        facts={facts}
        source={{ target_id: target.id, revision, run_id: run?.id, dirty: !!draft }}
        focusRun={!navigation && run?.plan.scope.matrix === matrix.key}
        disabled={disabled}
        change={change}
        inspect={inspect}
      />
      {(plan || (navigation?.view && !conflict)) &&
        selection &&
        !edit &&
        (!navigation || navigation.view) && (
          <Inspector
            key={route.sub}
            plan={plan ?? { definition, revision }}
            facts={facts}
            run={run}
            matrix={draft?.next}
            page={navigation ? base : undefined}
            selection={{ ...selection, matrix: matrix.key }}
            close={() => show(matrix.key, run?.id)}
            edit={setEdit}
            readOnly={disabled || !!draft}
            decision={
              <>
                {!run && !disabled && (
                  <Decision
                    matrix={matrix}
                    definition={definition}
                    selection={selection}
                    change={change}
                  />
                )}
                <CellExpectation
                  base={base}
                  definition={definition}
                  selection={selection}
                  pending={draft?.expectations}
                  change={
                    run || disabled
                      ? undefined
                      : (expectations) =>
                          setDraft(
                            expectations.length || delta.changed
                              ? { base, next: matrix, revision, definition, expectations }
                              : undefined,
                          )
                  }
                />
              </>
            }
          />
        )}
      {!run && edit && (
        <RuleEditor
          request={edit}
          onClose={() => setEdit(undefined)}
          onSaved={() => {
            notice('Shared rules updated.')
            setEdit(undefined)
            working()
          }}
        />
      )}
    </div>
  )
}
