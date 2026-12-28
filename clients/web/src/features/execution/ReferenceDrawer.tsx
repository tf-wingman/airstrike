import { useId, useState } from 'react'
import { History } from 'lucide-react'
import type { JudgeReference, Run } from '../../generated'
import { Button, Drawer, Field, Notice, Status, humanize, shortId, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRead } from '../agents/useRead'
import { checkId, decisions, verifyReference, type JudgeCheck } from './calibration'
import { Check, Evidence } from './evidence'
import { Output } from './output'
import { useReference, type Review } from './useReference'

type Subject = { run: Run; check: JudgeCheck }

function TrialEvidence({ run, check }: Subject) {
  const behavior = run.plan.definition.behaviors.find((item) => item.key === check.behavior)
  const job = run.jobs.find((item) => item.assignment_key === check.assignment_key)
  const trial = job?.trials.find((item) => item.id === check.trial_id)
  const attempt = trial?.attempts.find((item) => item.id === check.attempt_id)
  return (
    <div className="execution-trial">
      <Check result={check} run={run} job={job} />
      <dl className="execution-values">
        <dt>Rubric</dt>
        <dd>
          <Output text={behavior?.check.rubric || 'Unavailable'} />
        </dd>
        <dt>Assessment</dt>
        <dd>
          <code>{run.assessment.digest}</code>
        </dd>
      </dl>
      {attempt?.observations
        .filter((item) => item.step === check.step)
        .map((item, index) => (
          <details key={index} className="execution-disclosure">
            <summary>Observation and evidence</summary>
            <Evidence observation={item} runId={run.id} />
          </details>
        ))}
    </div>
  )
}

function RecordDetails({ entry }: { entry: JudgeReference }) {
  return (
    <div className="execution-trial">
      <div className="toolbar">
        <Status status={entry.verdict} />
        <span>
          Reviewer <code title={entry.reviewer_id}>{shortId(entry.reviewer_id)}</code>
        </span>
        <time className="muted" dateTime={entry.created_at}>
          {timestamp(entry.created_at)}
        </time>
      </div>
      <p>
        <Output text={entry.reason} />
      </p>
      <div className="muted small-text">
        Reference <code title={entry.id}>{shortId(entry.id)}</code>
        {entry.previous_id && (
          <>
            {' '}
            · Corrects <code title={entry.previous_id}>{shortId(entry.previous_id)}</code>
          </>
        )}
      </div>
    </div>
  )
}

function ReferenceHistory({ run, check }: Subject) {
  const { api } = useWorkspace()
  const { data, loading, error, reload } = useRead(checkId(check), async (signal) => {
    const entries = await api.referenceHistory(run.id, check.key, check.trial_id, signal)
    return entries.map((entry) => verifyReference(run, check, entry))
  })
  if (error)
    return (
      <Notice tone="danger">
        {error}{' '}
        <Button small onClick={reload} busy={loading}>
          Retry history
        </Button>
      </Notice>
    )
  if (!data) return <p role="status">Loading reference history…</p>
  return (
    <div className="stack">
      <h3>{data.length === 100 ? 'Latest 100 references' : 'Reference history'}</h3>
      {!data.length && <p className="muted">No references recorded.</p>}
      {data.map((entry) => (
        <RecordDetails key={entry.id} entry={entry} />
      ))}
    </div>
  )
}

export function ReferenceDrawer(props: Review) {
  const { run, check, current, close, refresh } = props
  const draft = useReference(props)
  const form = useId()
  const hint = useId()
  const [history, setHistory] = useState(false)
  return (
    <Drawer
      wide
      title="Review Judge grade"
      description={
        'Run ' +
        shortId(run.id) +
        ' · Trial ' +
        shortId(check.trial_id) +
        ' · Attempt ' +
        shortId(check.attempt_id)
      }
      onClose={close}
      busy={draft.busy}
      footer={
        <>
          <Button disabled={draft.busy} onClick={close}>
            {draft.writable ? 'Cancel' : 'Done'}
          </Button>
          {draft.writable && (
            <Button
              type="submit"
              form={form}
              variant="primary"
              busy={draft.busy}
              disabled={!draft.ready}
            >
              {current ? 'Correct reference' : 'Record reference'}
            </Button>
          )}
        </>
      }
    >
      <div className="stack execution-result-detail">
        <TrialEvidence run={run} check={check} />
        <div className="stack execution-contribution">
          <div className="spread calibration-reference-title">
            <h3>Human reference</h3>
            <Button
              small
              icon={History}
              aria-expanded={history}
              onClick={() => setHistory(!history)}
            >
              {history ? 'Hide history' : 'Show history'}
            </Button>
          </div>
          {current ? (
            <RecordDetails entry={current} />
          ) : (
            <p className="muted">No human reference yet.</p>
          )}
          {history && <ReferenceHistory key={current?.id} run={run} check={check} />}
        </div>
        {draft.writable && (
          <form
            id={form}
            className="stack execution-contribution"
            onSubmit={(event) => {
              event.preventDefault()
              void draft.save()
            }}
          >
            <Field label="Human decision">
              <select
                required
                disabled={draft.busy}
                value={draft.verdict}
                onChange={(event) =>
                  draft.setVerdict(decisions.find((item) => item === event.target.value) ?? '')
                }
              >
                <option value="">Choose a decision</option>
                {decisions.map((item) => (
                  <option key={item} value={item}>
                    {humanize(item)}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Reason"
              error={draft.invalid}
              hint={
                <span id={hint}>
                  {draft.bytes.toLocaleString()} / 1,024 UTF-8 bytes · Saved in reference history
                </span>
              }
            >
              <textarea
                required
                rows={3}
                disabled={draft.busy}
                aria-describedby={hint}
                aria-invalid={!!draft.invalid}
                value={draft.reason}
                onChange={(event) => draft.setReason(event.target.value)}
              />
            </Field>
            {draft.error && <Notice tone="danger">{draft.error}</Notice>}
            {refresh.stale ? (
              <Notice tone="warning">
                The data is out of date. Refresh before saving.{' '}
                <Button small busy={refresh.loading} onClick={refresh.reload}>
                  Refresh references
                </Button>
              </Notice>
            ) : (
              draft.changed && (
                <Notice tone="warning">
                  A new human reference arrived. Read it before correcting it.{' '}
                  <Button
                    small
                    disabled={draft.busy || refresh.loading}
                    onClick={draft.acceptLatest}
                  >
                    Use latest reference
                  </Button>
                </Notice>
              )
            )}
          </form>
        )}
      </div>
    </Drawer>
  )
}
