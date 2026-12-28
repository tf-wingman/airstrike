import { useState } from 'react'
import type { Definition, TargetDetail } from '../../generated'
import { Button, Dialog, Field, Notice, Search, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { needsOwner, sections, type Change } from './definition'
import './review.css'

export function formatJson(data: unknown) {
  // Preserve valid JSON for copying while exposing invisible text controls.
  return JSON.stringify(data, null, 2).replace(
    /[\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g,
    (char) => '\\u' + char.charCodeAt(0).toString(16).padStart(4, '0'),
  )
}

type Labels = { label: string; beforeLabel?: string }

function ChangeRow({ change, label, beforeLabel = 'Current' }: { change: Change } & Labels) {
  const [open, setOpen] = useState(false)
  return (
    <details className="settings-change" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>
        <span data-kind={change.kind}>{change.kind}</span>
        {sections[change.section]} <code>{change.key}</code>
      </summary>
      {open && (
        <div className="settings-compare">
          {change.before !== undefined && (
            <div>
              <span>{beforeLabel}</span>
              <pre>{formatJson(change.before)}</pre>
            </div>
          )}
          {change.after !== undefined && (
            <div>
              <span>{label}</span>
              <pre>{formatJson(change.after)}</pre>
            </div>
          )}
        </div>
      )}
    </details>
  )
}

export function Difference({ changes, ...labels }: { changes: Change[] } & Labels) {
  const [query, setQuery] = useState('')
  const [limit, setLimit] = useState(40)
  const needle = query.trim().toLowerCase()
  const visible = needle
    ? changes.filter((change) =>
        [change.key, change.kind, sections[change.section]].some((field) =>
          field.toLowerCase().includes(needle),
        ),
      )
    : changes
  if (!changes.length) return <p className="muted">No definition changes.</p>
  return (
    <div className="settings-difference">
      <div className="toolbar">
        <strong>
          {changes.length} {changes.length === 1 ? 'change' : 'changes'}
        </strong>
        {changes.length > 8 && (
          <Search
            value={query}
            onChange={(value) => {
              setLimit(40)
              setQuery(value)
            }}
            placeholder="Filter changes…"
          />
        )}
      </div>
      {visible.slice(0, limit).map((change) => (
        <ChangeRow key={change.section + '/' + change.key} change={change} {...labels} />
      ))}
      {!visible.length && <p className="muted">No matching changes.</p>}
      {visible.length > limit && (
        <Button small onClick={() => setLimit((n) => n + 40)}>
          Show more ({visible.length - limit} remaining)
        </Button>
      )}
    </div>
  )
}

type ReviewProps = {
  base: TargetDetail
  proposed: Definition
  changes: Change[]
  reason: string
  back: () => void
  close: () => void
}

function resetsOrigin({ kind, section, before, after }: Change) {
  if (
    kind !== 'Changed' ||
    !['hosts', 'resources', 'dimensions', 'campaigns', 'programs'].includes(section)
  )
    return false
  const origin = (entry: unknown) =>
    entry && typeof entry === 'object' && 'origin' in entry ? entry.origin : undefined
  const prior = origin(before)
  return (prior === 'inferred' || prior === 'approved') && prior === origin(after)
}

export function Review({ base, proposed, changes, reason, back, close }: ReviewProps) {
  const { target, stale, canWrite, saveDefinition, notice } = useWorkspace()
  const [note, setNote] = useState(reason)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const changed = target.id !== base.target.id || target.revision !== base.target.revision
  const restriction = stale
    ? 'Reconnect to save a revision.'
    : changed
      ? 'The Target changed after you started. Reopen it to compare against the latest revision.'
      : !canWrite
        ? 'Saving requires operator or owner access to an active Target.'
        : target.access !== 'owner' && needsOwner(changes)
          ? 'Only owners can change Hosts and resources.'
          : ''
  const disabled = !changes.length || !note.trim() || !!restriction

  async function save() {
    if (disabled || busy) return
    setBusy(true)
    setError('')
    try {
      await saveDefinition(proposed, note.trim(), base.target.revision)
      close()
      notice('Definition saved as a new revision.')
    } catch (reason) {
      setError(errorMessage(reason))
      setBusy(false)
    }
  }

  return (
    <Dialog
      wide
      title="Review definition changes"
      description={base.target.name + ' · Based on revision ' + base.target.revision}
      busy={busy}
      onClose={back}
      footer={
        <>
          <Button onClick={back} disabled={busy}>
            Back
          </Button>
          <Button variant="primary" onClick={save} disabled={disabled} busy={busy}>
            Save revision
          </Button>
        </>
      }
    >
      <div className="stack">
        <p className="muted">
          The new revision applies to future plans. Existing runs keep their original definitions.
        </p>
        {changes.some(resetsOrigin) && (
          <Notice>
            The server marks changed Hosts, resources, dimensions, Campaigns and Programs as Manual
            when the proposed JSON keeps their previous Inferred or Approved origin.
          </Notice>
        )}
        <Field label="Reason for change">
          <input value={note} required disabled={busy} onChange={(e) => setNote(e.target.value)} />
        </Field>
        {restriction && <Notice tone="warning">{restriction}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
        <Difference changes={changes} label="Proposed" />
      </div>
    </Dialog>
  )
}
