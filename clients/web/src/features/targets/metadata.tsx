import { useState } from 'react'
import type { Api } from '../../api'
import type { CreateTarget } from '../../generated'
import { pathFor } from '../../routes'
import { Button, Dialog, Field, Notice, errorMessage } from '../../ui'

const blank: CreateTarget = { name: '', description: '', source: '', source_revision: '' }

export function TargetFields({
  value,
  onChange,
}: {
  value: CreateTarget
  onChange: (value: CreateTarget) => void
}) {
  return (
    <>
      <Field label="Target name">
        <input
          required
          autoFocus
          placeholder="Project name"
          value={value.name}
          onChange={(e) => onChange({ ...value, name: e.target.value })}
        />
      </Field>
      <Field label="Description">
        <textarea
          rows={2}
          placeholder="What should this project test?"
          value={value.description}
          onChange={(e) => onChange({ ...value, description: e.target.value })}
        />
      </Field>
      <Field
        label="Source"
        hint="Optional repository, project directory or site. Leave credentials out."
      >
        <input
          placeholder="Source location"
          spellCheck={false}
          value={value.source}
          onChange={(e) => onChange({ ...value, source: e.target.value })}
        />
      </Field>
      <Field
        label="Source revision"
        hint="Use a commit, version or build ID to identify what runs should test."
      >
        <input
          placeholder="Optional"
          spellCheck={false}
          value={value.source_revision}
          onChange={(e) => onChange({ ...value, source_revision: e.target.value })}
        />
      </Field>
    </>
  )
}

export function NewTarget({ api, close }: { api: Api; close: () => void }) {
  const [draft, setDraft] = useState(blank)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function create() {
    if (!draft.name.trim() || busy) return
    setBusy(true)
    setError('')
    try {
      const created = await api.create({ ...draft, name: draft.name.trim() })
      close()
      location.hash = pathFor(created.id)
    } catch (reason) {
      setError(errorMessage(reason))
      setBusy(false)
    }
  }
  return (
    <Dialog
      title="New Target"
      onClose={close}
      busy={busy}
      footer={
        <>
          <Button variant="quiet" onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button
            type="submit"
            variant="primary"
            form="create-target"
            busy={busy}
            disabled={!draft.name.trim()}
          >
            Create Target
          </Button>
        </>
      }
    >
      <form
        id="create-target"
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void create()
        }}
      >
        <TargetFields value={draft} onChange={setDraft} />
        {error && <Notice tone="danger">{error}</Notice>}
      </form>
    </Dialog>
  )
}
