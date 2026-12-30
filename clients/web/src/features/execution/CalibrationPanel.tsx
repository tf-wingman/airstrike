import { useEffect, useMemo, useState } from 'react'
import { ChevronDown, ChevronRight, RefreshCw, Scale } from 'lucide-react'
import type { CalibrationGroup, JudgeReference, Run } from '../../generated'
import { Button, Field, Notice, Status, errorMessage, shortId } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRead } from '../agents/useRead'
import { checkId, comparison, eligibleChecks, type JudgeCheck } from './calibration'
import { ReferenceDrawer } from './ReferenceDrawer'
import { inaccessible } from './run-data'
import { Ratio } from './summary'
import type { Refresh } from './useReference'
import './calibration.css'

function Metrics({ group }: { group: CalibrationGroup }) {
  return (
    <>
      <div className="toolbar small-text muted">
        <span>
          Judge <code>{group.judge}</code>
        </span>
        <span>
          {group.provider} · {group.model} · {group.effort}
        </span>
        <span title={group.rubric_digest}>
          Rubric <code>{shortId(group.rubric_digest)}</code>
        </span>
      </div>
      <dl className="execution-coverage">
        <Ratio
          title="Reviewed"
          numerator={group.reviewed}
          denominator={group.eligible}
          units="eligible grades"
        />
        <Ratio
          title="False accepts"
          numerator={group.false_accepts}
          denominator={group.reference_fail}
          units="human failures"
        />
        <Ratio
          title="False rejects"
          numerator={group.false_rejects}
          denominator={group.reference_pass}
          units="human passes"
        />
        <Ratio
          title="Judge abstentions"
          numerator={group.abstentions}
          denominator={group.eligible}
          units="eligible grades"
        />
      </dl>
      <div className="toolbar small-text muted">
        <span>Agreements {group.agreements}</span>
        <span>Ambiguous human references {group.reference_inconclusive}</span>
        <span>Abstentions with a decisive human reference {group.reviewed_abstentions}</span>
        <span>Unavailable grades {group.unavailable}</span>
      </div>
    </>
  )
}

function Grades({
  run,
  checks,
  references,
  refresh,
}: {
  run: Run
  checks: JudgeCheck[]
  references: Map<string, JudgeReference>
  refresh: Refresh
}) {
  const [limit, setLimit] = useState(10)
  const [selected, setSelected] = useState<JudgeCheck>()
  const assignments = useMemo(
    () => new Map(run.plan.assignments.map((item) => [item.key, item])),
    [run],
  )
  if (!checks.length) return <p className="muted">No eligible grades for this expected behavior.</p>
  return (
    <div>
      <ul className="calibration-list" aria-label="Judge and human decisions">
        {checks.slice(0, limit).map((check) => {
          const key = checkId(check)
          const current = references.get(key)
          return (
            <li key={key}>
              <div>
                <strong>
                  {assignments.get(check.assignment_key)?.case || check.assignment_key} ·{' '}
                  {check.step}
                </strong>
                <div className="small-text muted">
                  Trial {shortId(check.trial_id)} · Attempt {shortId(check.attempt_id)}
                </div>
              </div>
              <div className="row">
                Judge <Status status={check.verdict} />
              </div>
              <div className="row">
                Human{' '}
                {current ? (
                  <Status status={current.verdict} />
                ) : (
                  <span className="muted">Unreviewed</span>
                )}
              </div>
              <Button small onClick={() => setSelected(check)}>
                Review grade
              </Button>
            </li>
          )
        })}
      </ul>
      {checks.length > limit && (
        <Button small onClick={() => setLimit(limit + 10)}>
          Show more grades
        </Button>
      )}
      {selected && (
        <ReferenceDrawer
          run={run}
          check={selected}
          current={references.get(checkId(selected))}
          refresh={refresh}
          close={() => setSelected(undefined)}
        />
      )}
    </div>
  )
}

function Comparison({ run, stale, checks }: { run: Run; stale: boolean; checks: JudgeCheck[] }) {
  const { api, watchReferences } = useWorkspace()
  const [behavior, setBehavior] = useState('')
  const {
    data: result,
    loading,
    error: fetchError,
    reload,
  } = useRead(JSON.stringify([run.target_id, run.id, run.assessment.digest]), async (signal) => {
    try {
      return comparison(run, checks, await api.calibration(run.id, signal))
    } catch (cause) {
      if (inaccessible(cause)) return errorMessage(cause)
      throw cause
    }
  })
  const data = typeof result === 'string' ? undefined : result
  const error = typeof result === 'string' ? result : fetchError
  useEffect(() => watchReferences(run.id, reload), [watchReferences, run.id, reload])
  const names = useMemo(
    () => new Map(run.plan.definition.behaviors.map((item) => [item.key, item.name])),
    [run],
  )
  const groups = data?.groups ?? []
  const selected =
    groups.find((group) => group.behavior === behavior) ??
    groups.find((group) => group.eligible) ??
    groups[0]
  return (
    <div className="calibration-body">
      <div className="spread">
        <p>
          Human references describe this sample. The official verdict, provisional grades and replay
          stay unchanged.
        </p>
        <Button small icon={RefreshCw} busy={loading} disabled={stale} onClick={reload}>
          Refresh calibration
        </Button>
      </div>
      {loading && !data && <p role="status">Loading human references…</p>}
      {error && <Notice tone="danger">{error}</Notice>}
      {data && !selected && <p className="muted">No Judge groups in this assessment.</p>}
      {data && selected && (
        <>
          <Field label="Expected behavior to review">
            <select value={selected.behavior} onChange={(event) => setBehavior(event.target.value)}>
              {groups.map((group) => (
                <option key={group.behavior} value={group.behavior}>
                  {names.get(group.behavior) || group.behavior} · {group.reviewed} of{' '}
                  {group.eligible} reviewed
                </option>
              ))}
            </select>
          </Field>
          <Metrics group={selected} />
          <Grades
            key={selected.behavior}
            run={run}
            checks={checks.filter((check) => check.behavior === selected.behavior)}
            references={data.references}
            refresh={{ stale: stale || !!error, loading, reload }}
          />
        </>
      )}
    </div>
  )
}

export function CalibrationPanel({ run, stale }: { run: Run; stale: boolean }) {
  const checks = useMemo(() => eligibleChecks(run), [run])
  const [open, setOpen] = useState(false)
  if (!checks.length) return null
  const Icon = open ? ChevronDown : ChevronRight
  return (
    <section className="calibration" aria-label="Judge calibration">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Scale size={16} aria-hidden />
        <strong>Judge calibration</strong>
        <span className="small-text muted">
          {checks.length} {checks.length === 1 ? 'grade' : 'grades'}
        </span>
        <Icon size={16} aria-hidden />
      </button>
      {open && <Comparison run={run} stale={stale} checks={checks} />}
    </section>
  )
}
