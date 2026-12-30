import { useMemo, useState } from 'react'
import { History } from 'lucide-react'
import type { Revision, TargetDetail } from '../../generated'
import { Button, Drawer, Field, Notice, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from '../agents/AskInChat'
import { useRead } from '../agents/useRead'
import { changesBetween, needsOwner } from './definition'
import { Difference, Review, formatJson } from './Review'
import { ExportDefinition } from './DefinitionSection'

export function RevisionInspector({ number, records }: { number: number; records: Revision[] }) {
  const { api, target, snapshot, canWrite, navigate } = useWorkspace()
  const [comparison, setComparison] = useState<number>()
  const [restore, setRestore] = useState<TargetDetail>()
  const record = records.find((item) => item.revision === number)
  const older = records.find((item) => item.revision < number)
  const baseline =
    comparison ?? (number === target.revision && older ? older.revision : target.revision)
  const historical = baseline !== target.revision
  const valid = Number.isInteger(number) && number >= 0 && number <= 2_147_483_647
  const selected = useRead(valid ? target.id + '/' + number : undefined, (signal) =>
    api.revision(number, signal),
  )
  const reference = useRead(
    valid && historical ? target.id + '/' + baseline : undefined,
    (signal) => api.revision(baseline, signal),
  )
  const from = historical ? reference.data : snapshot.definition
  const proposal = selected.data
  const current = restore ?? snapshot
  const restoreChanges = useMemo(
    () => (proposal ? changesBetween(current.definition, proposal) : []),
    [current.definition, proposal],
  )
  const changes = useMemo(
    () =>
      !from || !proposal
        ? []
        : from === current.definition
          ? restoreChanges
          : changesBetween(from, proposal),
    [from, proposal, current.definition, restoreChanges],
  )

  const restriction = !canWrite
    ? 'Restoring requires operator or owner access to an active, connected Target.'
    : !restoreChanges.length
      ? 'This definition matches the current revision.'
      : target.access !== 'owner' && needsOwner(restoreChanges)
        ? 'Only owners can restore changes to Hosts or resources.'
        : ''
  const close = () => navigate('settings', 'revisions')
  if (restore && proposal) {
    return (
      <Review
        base={restore}
        proposed={proposal}
        changes={restoreChanges}
        reason={`Restore definition from revision ${number}`}
        back={() => setRestore(undefined)}
        close={close}
      />
    )
  }

  return (
    <Drawer
      wide
      title={valid ? `Revision ${number}` : 'Invalid revision'}
      description={record && `${record.actor} · ${timestamp(record.created_at)}`}
      onClose={close}
      footer={
        proposal && (
          <>
            <AskInChat
              focus={{ page: 'settings', kind: 'revision', key: String(number) }}
              close={close}
            />
            <ExportDefinition definition={proposal} revision={number} />
            <Button
              variant="primary"
              icon={History}
              disabled={!!restriction}
              title={restriction || undefined}
              onClick={() => setRestore(snapshot)}
            >
              Review restore
            </Button>
          </>
        )
      }
    >
      <div className="stack settings-difference">
        {record && (
          <>
            <strong>{record.reason}</strong>
            <p className="muted small-text">
              Digest <code>{record.digest}</code>
            </p>
          </>
        )}
        {!valid && <Notice tone="danger">Select a revision from the history list.</Notice>}
        {selected.error && (
          <Notice tone="danger">
            <div className="spread">
              {selected.error}
              <Button small onClick={selected.reload}>
                Retry
              </Button>
            </div>
          </Notice>
        )}
        {selected.loading && <p role="status">Loading definition…</p>}
        {proposal && (
          <>
            <details>
              <summary>Revision JSON</summary>
              <textarea
                className="mono json-editor"
                aria-label="Revision JSON"
                rows={14}
                spellCheck={false}
                readOnly
                value={formatJson(proposal)}
              />
            </details>
            <Field
              label="Compare with"
              hint={`Showing changes from revision ${baseline} to revision ${number}.`}
            >
              <select value={baseline} onChange={(e) => setComparison(Number(e.target.value))}>
                <option value={target.revision}>Current revision ({target.revision})</option>
                {records
                  .filter((item) => item.revision !== target.revision && item.revision !== number)
                  .map((item) => (
                    <option key={item.revision} value={item.revision}>
                      Revision {item.revision}
                    </option>
                  ))}
              </select>
            </Field>
            {reference.error ? (
              <Notice tone="danger">
                <div className="spread">
                  {reference.error}
                  <Button small onClick={reference.reload}>
                    Retry comparison
                  </Button>
                </div>
              </Notice>
            ) : reference.loading ? (
              <p role="status">Loading comparison…</p>
            ) : (
              <Difference
                key={baseline}
                changes={changes}
                label={'Revision ' + number}
                beforeLabel={'Revision ' + baseline}
              />
            )}
            <p className="muted small-text">
              {restriction ||
                'Restoring creates a new revision from this definition. Source settings and access stay unchanged.'}
            </p>
          </>
        )}
      </div>
    </Drawer>
  )
}
