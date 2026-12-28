import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { Braces, List } from 'lucide-react'
import type { Definition } from '../../generated'
import { Button, Dialog, Field, JsonEditor, Notice, Search, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { noun, parseDraft, save, slug, toggle, type Entry } from './records'
import { useAccessReasons, usePage } from './shared'
import './editor.css'

interface EditorProps<T extends Entry> {
  initial: T
  creating: boolean
  onClose: () => void
  onSaved: (item: T) => void
  children: (item: T, patch: (change: Partial<T>) => void, base: Definition) => ReactNode
}

export function Editor<T extends Entry>({
  initial,
  creating,
  onClose,
  onSaved,
  children,
}: EditorProps<T>) {
  const { snapshot, revision, saveDefinition } = useWorkspace()
  const { operatorReason, ownerReason } = useAccessReasons()
  const [base] = useState(() => ({ definition: snapshot.definition, revision, initial }))
  const [draft, setDraft] = useState(initial)
  const [keyTyped, setKeyTyped] = useState(!creating || Boolean(initial.key))
  const [json, setJson] = useState<string | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const formId = useId()
  const form = useRef<HTMLFormElement>(null)
  const kind = noun(base.initial)
  const reason =
    revision !== base.revision
      ? 'This target changed. Copy your edits and reopen the latest revision.'
      : kind === 'campaign'
        ? operatorReason
        : ownerReason

  useEffect(() => {
    if (error) form.current?.querySelector('[role=alert]')?.scrollIntoView?.({ block: 'nearest' })
  }, [error])

  function mode() {
    setError('')
    if (json === null) {
      // Two map rows with the same key cannot round-trip through JSON.
      const invalid = form.current?.querySelector<HTMLInputElement>('[data-map] input:invalid')
      if (invalid) {
        invalid.reportValidity()
        return
      }
      setJson(JSON.stringify(draft, null, 2))
    } else {
      try {
        const parsed = parseDraft(json, base.initial)
        if (parsed.key !== draft.key) setKeyTyped(true)
        setDraft(parsed)
        setJson(null)
      } catch (err) {
        setError(errorMessage(err))
      }
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (reason || busy) return
    setError('')
    setBusy(true)
    try {
      const item = json === null ? draft : parseDraft(json, base.initial)
      const next = save(base.definition, item, creating ? undefined : base.initial)
      await saveDefinition(
        next,
        (creating ? 'Add ' : 'Edit ') + kind + ' ' + item.key,
        base.revision,
      )
      // A delayed save must not navigate after the user switches targets.
      if (form.current?.isConnected) onSaved(item)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      wide
      title={(creating ? 'Add ' : 'Edit ') + kind}
      description={'Revision ' + base.revision + ' · Changes apply to future plans.'}
      busy={busy}
      onClose={onClose}
      footer={
        <>
          <Button
            variant="quiet"
            icon={json === null ? Braces : List}
            disabled={busy}
            onClick={mode}
          >
            {json === null ? 'JSON' : 'Form'}
          </Button>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button form={formId} type="submit" variant="primary" busy={busy} disabled={!!reason}>
            {creating ? 'Add ' + kind : 'Save changes'}
          </Button>
        </>
      }
    >
      <form ref={form} id={formId} onSubmit={submit} className="stack inventory-form">
        {!creating && base.initial.origin && base.initial.origin !== 'manual' && (
          <Notice>
            Saving changes to this {base.initial.origin} {kind} sets its origin to Manual.
          </Notice>
        )}
        <fieldset disabled={busy} className="stack">
          {json !== null ? (
            <JsonEditor
              label={kind[0].toUpperCase() + kind.slice(1) + ' JSON'}
              value={json}
              onChange={setJson}
              rows={16}
              hint="Keep all required fields. Switch to Form to review your changes."
            />
          ) : (
            <>
              <div className="inventory-fields">
                <Field label="Name">
                  <input
                    required
                    value={draft.name}
                    onChange={(e) => {
                      const name = e.target.value
                      setDraft({ ...draft, name, key: keyTyped ? draft.key : slug(name) })
                    }}
                  />
                </Field>
                <Field
                  label="Key"
                  hint={creating ? 'Permanent within this target' : 'Permanent key'}
                >
                  <input
                    required
                    readOnly={!creating}
                    value={draft.key}
                    className="mono"
                    maxLength={64}
                    onChange={(e) => {
                      setKeyTyped(true)
                      setDraft({ ...draft, key: e.target.value })
                    }}
                  />
                </Field>
              </div>
              {children(draft, (change) => setDraft({ ...draft, ...change }), base.definition)}
            </>
          )}
        </fieldset>
        {reason && !busy && <Notice tone="warning">{reason}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
      </form>
    </Dialog>
  )
}

interface Option {
  key: string
  name: string
}

export function Selection({
  label,
  items,
  selected,
  onChange,
  all,
  empty,
}: {
  label: string
  items: Option[]
  selected: string[]
  onChange: (keys: string[]) => void
  all: string
  empty: string
}) {
  const [query, setQuery] = useState('')
  const search = query.trim().toLowerCase()
  const found = items.filter((item) => (item.name + ' ' + item.key).toLowerCase().includes(search))
  const page = usePage(found, label, 60, search)
  return (
    <fieldset
      className="inventory-selection"
      onKeyDown={(event) => {
        if (
          event.key === 'Enter' &&
          event.target instanceof HTMLInputElement &&
          event.target.type === 'search'
        )
          event.preventDefault()
      }}
    >
      <legend>{label}</legend>
      {items.length === 0 ? (
        <span className="small-text muted">{empty}</span>
      ) : (
        <>
          <div className="row spread">
            <span className="muted small-text" aria-live="polite">
              {selected.length ? selected.length + ' selected' : all}
            </span>
            {selected.length > 0 && (
              <Button small variant="quiet" onClick={() => onChange([])}>
                Clear
              </Button>
            )}
          </div>
          {items.length > 6 && (
            <Search
              label={'Filter ' + label.toLowerCase()}
              placeholder={'Filter ' + label.toLowerCase()}
              value={query}
              onChange={setQuery}
            />
          )}
          <div key={page.start} className="inventory-options">
            {page.visible.map((item) => (
              <label key={item.key} className="inventory-check">
                <input
                  type="checkbox"
                  checked={selected.includes(item.key)}
                  onChange={() => onChange(toggle(selected, item.key))}
                />
                <span>{item.name || item.key}</span>
                {item.name && item.name !== item.key && (
                  <code className="small-text muted">{item.key}</code>
                )}
              </label>
            ))}
            {!found.length && <span className="muted">No matches</span>}
          </div>
          {page.controls}
        </>
      )}
    </fieldset>
  )
}
