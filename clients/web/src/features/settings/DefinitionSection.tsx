import { useMemo, useRef, useState } from 'react'
import { Download, Pencil, Upload } from 'lucide-react'
import type { Definition, TargetDetail } from '../../generated'
import { Button, Dialog, JsonEditor, Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { changesBetween, parseDefinition, type Change } from './definition'
import { formatJson, Review } from './Review'

type Draft = {
  base: TargetDetail
  initial: string
  imported: boolean
}

export function ExportDefinition({
  definition,
  revision,
}: {
  definition: Definition
  revision: number
}) {
  const { target, notice } = useWorkspace()
  function download() {
    try {
      const link = document.createElement('a')
      link.download = `airstrike-${target.id}-r${revision}.json`
      link.href = URL.createObjectURL(
        new Blob([formatJson(definition)], { type: 'application/json' }),
      )
      try {
        link.click()
      } finally {
        setTimeout(() => URL.revokeObjectURL(link.href), 1000)
      }
    } catch {
      notice('Could not download the definition. Copy the JSON instead.', 'danger')
    }
  }
  return (
    <Button icon={Download} onClick={download}>
      Export JSON
    </Button>
  )
}

function EditDefinition({ draft, close }: { draft: Draft; close: () => void }) {
  const { base, initial, imported } = draft
  const [text, setText] = useState(initial)
  const [error, setError] = useState('')
  const [review, setReview] = useState<{ proposed: Definition; changes: Change[] }>()

  function processDraft(formatOnly: boolean) {
    setError('')
    try {
      if (formatOnly) {
        setText(formatJson(JSON.parse(text)))
        return
      }
      const proposed = parseDefinition(text, base.definition)
      const changes = changesBetween(base.definition, proposed)
      if (!changes.length) setError('No changes to review.')
      else setReview({ proposed, changes })
    } catch (reason) {
      setError(errorMessage(reason))
    }
  }

  if (review) {
    return (
      <Review
        {...review}
        base={base}
        reason={imported ? 'Import Target definition' : 'Edit Target definition in JSON'}
        back={() => setReview(undefined)}
        close={close}
      />
    )
  }
  return (
    <Dialog
      wide
      title={imported ? 'Import JSON' : 'Edit JSON'}
      description={base.target.name + ' · Revision ' + base.target.revision}
      onClose={close}
      footer={
        <>
          <Button variant="quiet" onClick={() => processDraft(true)}>
            Format JSON
          </Button>
          <Button onClick={close}>Cancel</Button>
          <Button variant="primary" onClick={() => processDraft(false)}>
            Review changes
          </Button>
        </>
      }
    >
      <div className="stack">
        <p className="muted">
          Each array replaces that whole collection. Omit an array to keep it unchanged. An empty
          array clears the collection.
        </p>
        <JsonEditor
          rows={18}
          label="Definition JSON"
          value={text}
          onChange={(value) => {
            setText(value)
            setError('')
          }}
        />
        {error && <Notice tone="danger">{error}</Notice>}
      </div>
    </Dialog>
  )
}

export function DefinitionSection() {
  const { snapshot, target, stale, canWrite } = useWorkspace()
  const input = useRef<HTMLInputElement>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [draft, setDraft] = useState<Draft>()
  const current = useMemo(() => formatJson(snapshot.definition), [snapshot.definition])
  const restriction = stale
    ? 'Reconnect to edit or import a definition.'
    : canWrite
      ? ''
      : 'Editing requires operator or owner access to an active Target.'

  async function importFile(file: File) {
    if (restriction || loading) return
    setLoading(true)
    setError('')
    try {
      setDraft({ base: snapshot, initial: await file.text(), imported: true })
    } catch {
      setError('Could not read the selected file. Choose a local JSON file.')
    } finally {
      setLoading(false)
    }
  }

  return (
    <section className="settings-section stack">
      <div className="settings-heading">
        <div className="settings-copy">
          <h2>Definition JSON</h2>
          <p>
            Includes the inventory, matrix, cases, campaigns, Agents and Programs. Access, source
            metadata and run history stay with this Target.
          </p>
          {restriction && <p>{restriction}</p>}
        </div>
        <div className="toolbar">
          <ExportDefinition definition={snapshot.definition} revision={target.revision} />
          {!restriction && (
            <>
              <input
                type="file"
                hidden
                ref={input}
                accept=".json,application/json"
                aria-label="Definition file"
                onChange={(event) => {
                  const file = event.target.files?.[0]
                  event.target.value = ''
                  if (file) void importFile(file)
                }}
              />
              <Button icon={Upload} busy={loading} onClick={() => input.current?.click()}>
                Import JSON
              </Button>
              <Button
                icon={Pencil}
                disabled={loading}
                onClick={() => {
                  setError('')
                  setDraft({ base: snapshot, initial: current, imported: false })
                }}
              >
                Edit JSON
              </Button>
            </>
          )}
        </div>
      </div>
      {error && <Notice tone="danger">{error}</Notice>}
      <textarea
        readOnly
        spellCheck={false}
        aria-label="Current definition JSON"
        className="mono json-editor"
        value={current}
        rows={22}
      />
      {draft && <EditDefinition draft={draft} close={() => setDraft(undefined)} />}
    </section>
  )
}
