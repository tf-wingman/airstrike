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
import type { CellIntent, Definition, Run, SpecMatrix } from '../../generated'
import { HistoryControl } from '../../shell/HistoryControl'
import { Button, Notice, errorMessage, shortId, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { scopeLabel } from '../execution/summary'
import { count, OriginLabel } from '../resources/shared'
import { caseMatrixIndex } from './case-link'
import { updateEntries } from './declarations'
import type { MatrixDraft } from './drafts'
import { Inspector } from './Inspector'
import { attachResults, type Selection } from './projection'
import { RuleEditor, type RuleEdit } from './RuleEditor'
import { usePreview } from './Scope'
import { changes, rowKey, setIntent, sheetResults, type Area } from './sheet'
import { SpecGrid } from './SpecGrid'
import './spec-page.css'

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

export function resolveMatrix(
  definition: Definition,
  key?: string,
  selection?: Selection,
  run?: Run,
) {
  const matrices = definition.matrices ?? []
  if (key) return matrices.find((m) => m.key === key)
  if (!matrices.length) return
  // Carry older links into a named sheet only when it contains the same
  // requirement. Partial pivots remain available in the legacy grid.
  if (selection) {
    const action =
      selection.action ?? definition.behaviors.find((b) => b.key === selection.behavior)?.action
    return matrices.find((m) => {
      const columns = [
        selection.behavior && 'behavior:' + selection.behavior,
        action && 'action:' + action,
      ]
      const variant = selection.configuration
      const wanted = variant && rowKey(m.dimensions, variant)
      return m.variants.some(
        (v) =>
          (!variant || (wanted !== undefined && rowKey(m.dimensions, v.config) === wanted)) &&
          columns.some((column) => column && v.cells[column] === 'required'),
      )
    })
  }
  if (run) {
    if (run.plan.scope.matrix) return matrices.find((m) => m.key === run.plan.scope.matrix)
    const selected = run.plan.obligations.filter((item) => item.disposition === 'selected')
    if (selected.length)
      return matrices.find((m) => sheetResults(definition, m, selected, true).size) ?? matrices[0]
  }
  return matrices[0]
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
  if (!selection.configuration) return null
  const key = rowKey(matrix.dimensions, selection.configuration)
  const index = matrix.variants.findIndex((row) => rowKey(matrix.dimensions, row.config) === key)
  const action =
    selection.action ?? definition.behaviors.find((b) => b.key === selection.behavior)?.action
  const explicit = 'behavior:' + selection.behavior
  const column =
    selection.behavior && matrix.columns.includes(explicit) ? explicit : 'action:' + action
  if (index < 0 || key === undefined || !matrix.columns.includes(column)) return null
  return (
    <label className="spec-decision">
      {column.startsWith('action:') ? 'Action coverage' : 'Coverage'}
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
  matrix: current,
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
  const { snapshot, revision, runs, navigate, notice, canWrite, saveDefinition, route, launch } =
    useWorkspace()
  const [edit, setEdit] = useState<RuleEdit>()
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const base = draft?.base ?? current
  const matrix = draft?.next ?? current
  const delta = changes(base, matrix)
  const definition = draft?.definition ?? run?.plan.definition ?? snapshot.definition
  const matrices = definition.matrices ?? []
  const currentItem = snapshot.definition.matrices?.find((m) => m.key === matrix.key)
  const conflict = !!draft && draft.revision !== revision
  const disabled = busy || conflict || !canWrite || stale
  const canLaunch = !disabled && !draft && !run
  const preview = usePreview(!run && !conflict, { matrix: matrix.key })
  const plan = run?.plan ?? preview.plan
  const facts = useMemo(
    () => attachResults(plan?.obligations ?? [], run?.assessment.cells),
    [plan, run],
  )
  const cases = useMemo(() => {
    const matches = caseMatrixIndex(definition)
    return definition.cases.filter((test) => matches(test, { matrix: matrix.key }).length)
  }, [definition, matrix.key])
  const latest = runs[0]
  const show = (key?: string, id?: string) =>
    navigate('matrix', id, key ? matrixLink(key) : undefined)
  const working = () => show(currentItem?.key)
  const inspect = (next: Selection) =>
    navigate('matrix', run?.id, JSON.stringify({ ...next, matrix: matrix.key }))
  const chooseRun = (id: string) => navigate('matrix', id, matrixLink(matrix.key))

  function change(area: Area, intent?: CellIntent, individual = false) {
    if (disabled || run) return
    try {
      const next = setIntent(matrix, area, intent, individual)
      setFailure('')
      setDraft(changes(base, next).changed ? { base, next, revision, definition } : undefined)
    } catch (error) {
      setFailure(errorMessage(error))
    }
  }
  async function save() {
    if (!draft || disabled || run) return
    setFailure('')
    setBusy(true)
    try {
      const next = updateEntries(matrices, matrix.key, draft.next)
      await saveDefinition(
        { ...definition, matrices: next },
        'Update ' +
          matrix.key +
          ' · ' +
          count(delta.changed, 'cell') +
          ' changed · ' +
          delta.added +
          ' ticked · ' +
          delta.removed +
          ' unticked',
        draft.revision,
      )
      setDraft(undefined)
      notice(count(delta.changed, 'decision') + ' saved.')
    } catch (error) {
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
                  {m.name || m.key} · {count(m.variants.length, 'variant')}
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
              disabled={
                !canLaunch ||
                !matrix.variants.some(({ cells }) => Object.values(cells).includes('required'))
              }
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
              {count(delta.changed, 'change')} · {delta.added} ticked · {delta.removed} unticked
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
            {canWrite && (
              <Button icon={Pencil} disabled={disabled} onClick={() => editMatrix(matrix)}>
                Edit matrix
              </Button>
            )}
          </div>
        )}
      </div>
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
          The plan is partial. Only checks included in the plan can show evidence.
        </Notice>
      )}
      <SpecGrid
        launchRow={canLaunch ? (variant) => launch({ matrix_id: matrix.key, variant }) : undefined}
        showSpecification={run && currentItem ? working : undefined}
        matrix={matrix}
        base={base}
        definition={definition}
        facts={facts}
        frozen={!!run}
        focusRun={run?.plan.scope.matrix === matrix.key}
        disabled={disabled}
        change={change}
        inspect={inspect}
      />
      {plan && selection && !edit && (
        <Inspector
          key={route.sub}
          plan={plan}
          facts={facts}
          run={run}
          matrix={draft?.next}
          selection={{ ...selection, matrix: matrix.key }}
          close={() => show(matrix.key, run?.id)}
          edit={setEdit}
          readOnly={disabled || !!draft}
          decision={
            !run &&
            !disabled && (
              <Decision
                matrix={matrix}
                definition={definition}
                selection={selection}
                change={change}
              />
            )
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
