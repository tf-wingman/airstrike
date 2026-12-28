import { useState } from 'react'
import { Archive, ArchiveRestore, Pencil, ScanSearch } from 'lucide-react'
import type { CreateTarget } from '../../generated'
import { Button, Dialog, Notice, errorMessage, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { TargetFields } from '../targets/metadata'
import { TargetGlyph } from '../targets/directory'

type Action = 'edit' | 'archive' | 'restore'
const labels: Record<Action, string> = {
  edit: 'Edit details',
  archive: 'Archive Target',
  restore: 'Restore Target',
}

function ChangeDetails({ action, close }: { action: Action; close: () => void }) {
  const { api, target, stale, runs, refresh, notice } = useWorkspace()
  const [base] = useState(target)
  const [draft, setDraft] = useState<CreateTarget>(() => ({
    name: base.name,
    description: base.description,
    source: base.source,
    source_revision: base.source_revision,
  }))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const blocked = stale
    ? 'Reconnect before continuing.'
    : target.access !== 'owner'
      ? 'Only an owner can update this Target.'
      : base.id !== target.id ||
          base.revision !== target.revision ||
          base.archived !== target.archived
        ? 'This Target changed. Copy any edits and reopen the latest revision.'
        : ''
  const unfinished = runs.filter((run) => !run.finished_at).length

  async function submit() {
    if (blocked || busy || !draft.name.trim()) return
    setError('')
    setBusy(true)
    try {
      await api.update({
        ...draft,
        name: action === 'edit' ? draft.name.trim() : draft.name,
        archived: action === 'archive',
        revision: base.revision,
      })
    } catch (reason) {
      setBusy(false)
      setError(errorMessage(reason))
      return
    }
    close()
    notice(
      action === 'edit'
        ? 'Target details updated.'
        : action === 'archive'
          ? 'Target archived.'
          : 'Target restored.',
    )
    await refresh()
  }

  return (
    <Dialog
      title={labels[action]}
      description={base.name + ' · Revision ' + base.revision}
      busy={busy}
      onClose={close}
      footer={
        <>
          <Button onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button
            type="submit"
            form="target-metadata"
            variant={action === 'archive' ? 'danger' : 'primary'}
            disabled={!!blocked || !draft.name.trim()}
            busy={busy}
          >
            {action === 'edit' ? 'Save details' : labels[action]}
          </Button>
        </>
      }
    >
      <form
        id="target-metadata"
        className="stack"
        onSubmit={(event) => {
          event.preventDefault()
          void submit()
        }}
      >
        {action === 'edit' ? (
          <TargetFields value={draft} onChange={setDraft} />
        ) : action === 'archive' ? (
          <>
            <p>Members will keep read access. An owner can restore this Target later.</p>
            {unfinished > 0 && (
              <Notice tone="warning">
                Unfinished runs ({unfinished}) may need attention. Review them in Runs before
                archiving.
              </Notice>
            )}
          </>
        ) : (
          <p>Members will regain the ability to edit and start runs according to their access.</p>
        )}
        {blocked && <Notice tone="warning">{blocked}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
      </form>
    </Dialog>
  )
}

export function General() {
  const { target, snapshot, canWrite, stale, navigate } = useWorkspace()
  const [action, setAction] = useState<Action>()
  const owner = target.access === 'owner'
  const coordinator = snapshot.definition.agents.find(
    (agent) => agent.role === 'coordinator' && !agent.disabled,
  )
  const discoveryIssue = stale
    ? 'Reconnect to start discovery.'
    : target.archived
      ? 'Restore the Target to start discovery.'
      : !canWrite
        ? 'Discovery requires operator or owner access.'
        : !coordinator
          ? 'Enable a Coordinator in Agents to start discovery.'
          : ''
  const archiveAction = target.archived ? 'restore' : 'archive'

  return (
    <>
      <section className="settings-section">
        <div className="settings-heading">
          <div className="row">
            <TargetGlyph id={target.id} />
            <h2>{target.name}</h2>
          </div>
          {owner && !target.archived && (
            <Button
              small
              icon={Pencil}
              onClick={() => setAction('edit')}
              disabled={stale}
              title={stale ? 'Reconnect to edit.' : undefined}
            >
              Edit details
            </Button>
          )}
        </div>
        <dl className="settings-data">
          <dt>Target ID</dt>
          <dd className="mono">{target.id}</dd>
          <dt>Description</dt>
          <dd>{target.description || '—'}</dd>
          <dt>Source</dt>
          <dd className="mono">{target.source || '—'}</dd>
          <dt>Source revision</dt>
          <dd className="mono">{target.source_revision || '—'}</dd>
          <dt>Created</dt>
          <dd>{timestamp(target.created_at)}</dd>
          <dt>Updated</dt>
          <dd>{timestamp(target.updated_at)}</dd>
        </dl>
      </section>
      <section className="settings-section settings-heading">
        <div className="settings-copy">
          <h2>Source discovery</h2>
          <p>
            The source above identifies what to test. A server administrator separately grants the
            Coordinator access to project files.
          </p>
          <p>
            Open a discovery request in Chat to scan or rescan the project. Review it before
            sending.
          </p>
          {discoveryIssue && <p>{discoveryIssue}</p>}
        </div>
        <Button
          icon={ScanSearch}
          disabled={!!discoveryIssue}
          title={discoveryIssue || undefined}
          onClick={() => coordinator && navigate('chat', coordinator.key, '~discover')}
        >
          Open discovery
        </Button>
      </section>
      <section className="settings-section settings-heading">
        <div className="settings-copy">
          <h2>Archive and retention</h2>
          <p>
            {target.archived
              ? 'This Target is read-only. Members can still inspect revisions and results.'
              : 'Archiving makes the Target read-only and preserves revisions and results.'}{' '}
            Ask your administrator about data retention.
          </p>
          {!owner && <p>Only an owner can archive or restore a Target.</p>}
        </div>
        {owner && (
          <Button
            variant={target.archived ? 'primary' : 'danger'}
            icon={target.archived ? ArchiveRestore : Archive}
            disabled={stale}
            title={stale ? 'Reconnect to change the archive state.' : undefined}
            onClick={() => setAction(archiveAction)}
          >
            {labels[archiveAction]}
          </Button>
        )}
      </section>
      {action && <ChangeDetails action={action} close={() => setAction(undefined)} />}
    </>
  )
}
