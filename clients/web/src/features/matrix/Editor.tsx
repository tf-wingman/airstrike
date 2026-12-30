import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { Braces, List, Trash2 } from 'lucide-react'
import type { Definition, Task } from '../../generated'
import { Button, Dialog, Field, JsonEditor, Notice, errorMessage, humanize } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Selection } from '../resources/editor'
import { withFilter } from '../resources/records'
import {
  keyPattern,
  newStep,
  newTask,
  references,
  sections,
  suggestKey,
  updateEntries,
  type Entry,
  type Section,
} from './declarations'

export type EditRequest = {
  [K in Section]: { section: K; value: Entry<K>; creating?: boolean }
}[Section]

export type EditActions = { onClose: () => void; onSaved: (item: Entry | null) => void }

export function Filters({
  definition,
  value,
  onChange,
}: {
  definition: Definition
  value: Entry<'behaviors'>['when']
  onChange: (value: Entry<'behaviors'>['when']) => void
}) {
  if (!definition.dimensions.length) return null
  return (
    <div className="inventory-fields">
      {definition.dimensions.map((dimension) => (
        <Selection
          key={dimension.key}
          label={dimension.name}
          items={dimension.values.map((key) => ({ key, name: key }))}
          selected={Object.hasOwn(value, dimension.key) ? value[dimension.key] : []}
          onChange={(values) => onChange(withFilter(value, dimension.key, values))}
          all="All values"
          empty="No values defined"
        />
      ))}
    </div>
  )
}

// Guard controlled inputs on the round trip from JSON. The server validates
// references, comparators, execution permissions and planner constraints.
function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}
function strings(value: unknown) {
  return Array.isArray(value) && value.every((item) => typeof item === 'string')
}
function hasShape(value: unknown, sample: object) {
  if (!object(value) || Object.keys(value).length !== Object.keys(sample).length) return false
  return Object.entries(sample).every(([key, expected]): boolean => {
    if (!Object.hasOwn(value, key)) return false
    const field = value[key]
    if (key === 'steps')
      return (
        Array.isArray(field) &&
        ('kind' in sample || field.every((step) => hasShape(step, newStep([]))))
      )
    if (key === 'task') {
      if (!object(field) || typeof field.kind !== 'string') return false
      const task = newTask(field.kind as Task['kind'])
      return !!task && hasShape(field, task)
    }
    if (key === 'routes')
      return (
        Array.isArray(field) &&
        field.length > 0 &&
        field.length <= 1024 &&
        field.every((route) => hasShape(route, { command: '', when: {} }))
      )
    if (key === 'when') return object(field) && Object.values(field).every(strings)
    if (key === 'labels' || key === 'claims')
      return (
        object(field) &&
        Object.values(field).every((v) => typeof v === (key === 'claims' ? 'number' : 'string'))
      )
    if (Array.isArray(expected)) return strings(field)
    if (object(expected)) return hasShape(field, expected)
    return typeof expected === typeof field
  })
}

export function Editor<T extends Entry>({
  section,
  value,
  creating,
  onSaved,
  onClose,
  children,
}: EditActions & {
  section: Section
  value: T
  creating?: boolean
  children: (draft: T, update: (change: Partial<T>) => void, definition: Definition) => ReactNode
}) {
  const { snapshot, revision, canWrite, stale, saveDefinition } = useWorkspace()
  const [base] = useState(() => ({ definition: snapshot.definition, revision, value }))
  const [draft, setDraft] = useState(value)
  const [customKey, setCustomKey] = useState(!creating || !!value.key)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [json, setJson] = useState<string | null>(null)
  const [removing, setRemoving] = useState(false)
  const id = useId()
  const form = useRef<HTMLFormElement>(null)
  const name = sections[section]
  const dimensionOrigin = 'values' in base.value ? base.value.origin : undefined
  const priorOrigin = 'source' in base.value ? base.value.origin : undefined
  const blockers = removing ? references(base.definition, section, base.value.key) : []
  const verb = removing ? 'Remove' : creating ? 'Add' : 'Edit'
  const disabled = stale
    ? 'Reconnect before saving changes.'
    : !canWrite
      ? 'Editing requires operator access on an active target.'
      : base.revision !== revision
        ? 'This target changed. Copy your edits and reopen the latest revision.'
        : ''
  useEffect(() => {
    if (!busy && (error || disabled))
      form.current?.lastElementChild?.scrollIntoView?.({ block: 'nearest' })
  }, [error, disabled, busy])

  function input(): T {
    if (json === null) return draft
    const parsed: unknown = JSON.parse(json)
    if (section === 'dimensions' && object(parsed)) {
      if (Object.hasOwn(parsed, 'origin') && parsed.origin !== dimensionOrigin)
        throw new Error('Keep the dimension origin unchanged.')
      if (dimensionOrigin) parsed.origin = dimensionOrigin
    }
    if (!hasShape(parsed, base.value))
      throw new Error('Check the JSON keys and value types. Include all fields in the declaration.')
    return parsed as T
  }

  function toggleJson() {
    setError('')
    if (json === null) {
      const invalid = form.current?.querySelector<HTMLInputElement>(
        '[data-map] input:invalid, [data-json]:invalid',
      )
      if (invalid) return void invalid.reportValidity()
      setJson(JSON.stringify(draft, null, 2))
    } else {
      try {
        const parsed = input()
        if (!creating && parsed.key !== base.value.key)
          throw new Error('A saved key cannot change.')
        if (parsed.key !== draft.key) setCustomKey(true)
        setDraft(parsed)
        setJson(null)
      } catch (err) {
        setError(errorMessage(err))
      }
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (disabled || busy || blockers.length) return
    setBusy(true)
    setError('')
    try {
      const item = removing ? null : input()
      if (item && !new RegExp('^' + keyPattern + '$').test(item.key))
        throw new Error('Use a 1–64 character key starting with a letter or digit.')
      if (item && 'name' in item && !item.name.trim()) throw new Error('Enter a name.')
      const next = updateEntries<Entry>(
        base.definition[section],
        creating ? undefined : base.value.key,
        item,
      )
      await saveDefinition(
        { ...base.definition, [section]: next },
        `${verb} ${name} ${item?.key ?? base.value.key}`,
        base.revision,
      )
      if (form.current?.isConnected) onSaved(item)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      title={verb + ' ' + name}
      wide={!removing}
      onClose={onClose}
      busy={busy}
      description={`Revision ${base.revision} · Changes apply to future plans.`}
      footer={
        <>
          {!creating && !removing && (
            <Button
              variant="quiet"
              icon={Trash2}
              disabled={busy || !!disabled}
              onClick={() => {
                setError('')
                setRemoving(true)
              }}
            >
              Remove
            </Button>
          )}
          {!removing && (
            <Button
              variant="quiet"
              icon={json === null ? Braces : List}
              onClick={toggleJson}
              disabled={busy}
            >
              {json === null ? 'JSON' : 'Form'}
            </Button>
          )}
          <Button
            disabled={busy}
            onClick={() => {
              if (removing) {
                setRemoving(false)
                setError('')
              } else onClose()
            }}
          >
            {removing ? 'Back' : 'Cancel'}
          </Button>
          <Button
            type="submit"
            form={id}
            variant={removing ? 'danger' : 'primary'}
            busy={busy}
            disabled={!!disabled || !!blockers.length}
          >
            {removing || creating ? verb + ' ' + name : 'Save changes'}
          </Button>
        </>
      }
    >
      <form ref={form} id={id} className="stack inventory-form" onSubmit={submit}>
        {!removing && dimensionOrigin && dimensionOrigin !== 'manual' && (
          <Notice>
            {humanize(dimensionOrigin)} dimension. Editing it here changes its origin to Manual.
          </Notice>
        )}
        {!creating &&
          !removing &&
          priorOrigin &&
          priorOrigin !== 'manual' &&
          (json !== null || ('source' in draft && draft.origin === priorOrigin)) && (
            <Notice>
              {humanize(priorOrigin)} {name}. Saving edits changes its origin to Manual unless you
              choose a different origin.
            </Notice>
          )}
        <fieldset disabled={busy} className="stack">
          {removing ? (
            <>
              <p>
                Remove <strong>{base.value.key}</strong> from the working revision? Frozen runs keep
                their original definitions.
              </p>
              {!!blockers.length && (
                <Notice tone="warning">
                  Update these references first.
                  <ul>
                    {blockers.map((text, i) => (
                      <li key={i}>{text}</li>
                    ))}
                  </ul>
                </Notice>
              )}
            </>
          ) : json !== null ? (
            <JsonEditor
              label={humanize(name) + ' JSON'}
              value={json}
              onChange={setJson}
              rows={16}
              hint="Keep every field. Switch to Form to review changes."
            />
          ) : (
            <>
              <div className="inventory-fields">
                {'name' in draft && (
                  <Field label="Name">
                    <input
                      value={draft.name}
                      required
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          name: e.target.value,
                          key: customKey ? draft.key : suggestKey(e.target.value),
                        })
                      }
                    />
                  </Field>
                )}
                <Field
                  label="Key"
                  hint={creating ? 'Permanent within this target' : 'Permanent key'}
                >
                  <input
                    value={draft.key}
                    required
                    readOnly={!creating}
                    className="mono"
                    maxLength={64}
                    pattern={keyPattern}
                    title="Use letters, digits, periods, hyphens or underscores. Start with a letter or digit."
                    onChange={(e) => {
                      setCustomKey(true)
                      setDraft({ ...draft, key: e.target.value })
                    }}
                  />
                </Field>
              </div>
              {'description' in draft && (
                <Field label="Description">
                  <textarea
                    rows={2}
                    value={draft.description}
                    onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                  />
                </Field>
              )}
              {children(
                draft,
                (change) => setDraft((current) => ({ ...current, ...change })),
                base.definition,
              )}
              {'source' in draft && (
                <div className="inventory-fields">
                  <Field label="Origin">
                    <select
                      value={draft.origin}
                      onChange={(e) => setDraft({ ...draft, origin: e.target.value })}
                    >
                      <option value="manual">Manual</option>
                      <option value="inferred">Inferred</option>
                      <option value="approved">Approved</option>
                    </select>
                  </Field>
                  <Field label="Source">
                    <input
                      value={draft.source}
                      onChange={(e) => setDraft({ ...draft, source: e.target.value })}
                    />
                  </Field>
                </div>
              )}
            </>
          )}
        </fieldset>
        {disabled && !busy && <Notice tone="warning">{disabled}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
      </form>
    </Dialog>
  )
}
