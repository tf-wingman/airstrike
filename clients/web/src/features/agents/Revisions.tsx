import { useId, useState, type FormEvent, type ReactNode } from 'react'
import { Braces, List } from 'lucide-react'
import type { Agent, Definition, Program, ProgramRole } from '../../generated'
import { Button, Dialog, Field, JsonEditor, Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { keyError, upsert, withProgram } from './definitions'
import './agents.css'

type Entry = Agent | Program

function readDraft<T extends Entry>(json: string, original: T, creating: boolean): T {
  const candidate = JSON.parse(json)
  if (
    !candidate ||
    typeof candidate !== 'object' ||
    Object.keys(candidate).length !== Object.keys(original).length ||
    Object.entries(original).some(([key, value]) => typeof candidate[key] !== typeof value)
  )
    throw new Error('Keep all fields and their original types.')
  if (!creating && candidate.key !== original.key) throw new Error('The key is permanent.')
  if ('role' in original) {
    if (candidate.role !== original.role) throw new Error('Create a new Agent to change the role.')
    if (!['codex', 'opencode'].includes(candidate.provider)) throw new Error('Unknown provider.')
  } else if (
    candidate.kind !== original.kind ||
    candidate.parent !== original.parent ||
    candidate.origin !== original.origin
  ) {
    throw new Error('Keep the Program kind, parent and origin unchanged.')
  }
  return candidate
}

export function editRestriction(canWrite: boolean, stale: boolean) {
  if (stale) return 'Reconnect to make changes.'
  if (!canWrite) return 'Operator access to an unarchived Target is required.'
}

interface Props<T extends Entry> {
  initial: T
  title: string
  role: ProgramRole
  creating: boolean
  validate?: (item: T) => string | undefined
  onClose: () => void
  children: (item: T, patch: (change: Partial<T>) => void, base: Definition) => ReactNode
}

export function RevisionEditor<T extends Entry>({
  initial,
  title,
  role,
  creating,
  onClose,
  validate,
  children,
}: Props<T>) {
  const { snapshot, canWrite, stale, revision, saveDefinition, catalog, notice } = useWorkspace()
  const [base] = useState(() => ({ definition: snapshot.definition, revision, initial }))
  const [draft, setDraft] = useState<T>(initial)
  const [json, setJson] = useState<string | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const id = useId()
  const restriction =
    editRestriction(canWrite, stale) ??
    (revision !== base.revision
      ? 'This Target changed. Copy your edits and reopen the latest revision.'
      : undefined)
  const { programs, agents } = base.definition
  const collision = creating
    ? keyError(draft.key, 'role' in draft ? agents : [...programs, ...catalog.roles])
    : undefined

  function patch(change: Partial<T>) {
    setDraft((old) => ({ ...old, ...change }))
    setError('')
  }

  function toggleJson() {
    setError('')
    if (json === null) {
      setJson(JSON.stringify(draft, null, 2))
    } else {
      try {
        setDraft(readDraft(json, base.initial, creating))
        setJson(null)
      } catch (err) {
        setError(errorMessage(err))
      }
    }
  }

  async function save(event: FormEvent) {
    event.preventDefault()
    if (busy || restriction || collision || json !== null) return
    if (!draft.name.trim()) return setError('Give this entry a name.')
    if ('role' in draft && !draft.disabled && !draft.model.trim())
      return setError('Choose a model.')
    if ('content' in draft && !draft.content.trim()) return setError('Enter the Program content.')
    const issue = validate?.(draft)
    if (issue) return setError(issue)
    setError('')
    setBusy(true)
    try {
      const next =
        'role' in draft
          ? { ...base.definition, agents: upsert(agents, draft) }
          : withProgram(base.definition, draft)
      await saveDefinition(next, title + ' · ' + draft.key, base.revision)
      if ('role' in draft) notice('Saved Agent ' + draft.key + '.')
      else
        notice(
          'Program ' +
            draft.key +
            (draft.active ? ' saved and active for future plans.' : ' saved as inactive.'),
        )
      onClose()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      wide
      title={title}
      description={role.name + ' · Target revision ' + base.revision}
      onClose={onClose}
      busy={busy}
      footer={
        <>
          <Button
            variant="quiet"
            icon={json === null ? Braces : List}
            disabled={busy}
            onClick={toggleJson}
          >
            {json === null ? 'JSON' : 'Review changes'}
          </Button>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          {json === null && (
            <Button
              form={id}
              type="submit"
              variant="primary"
              disabled={!!restriction || !!collision}
              busy={busy}
            >
              Save changes
            </Button>
          )}
        </>
      }
    >
      <form id={id} className="stack" onSubmit={save}>
        <fieldset disabled={busy} className="stack agents-fields">
          {json !== null ? (
            <JsonEditor
              label={role.name + ' JSON'}
              hint="Review changes in the form before saving."
              rows={16}
              value={json}
              onChange={setJson}
            />
          ) : (
            <>
              <div className="agents-columns">
                <Field label="Name">
                  <input
                    required
                    value={draft.name}
                    onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                  />
                </Field>
                <Field
                  label="Key"
                  error={collision}
                  hint={creating ? 'Permanent within this Target' : 'Permanent key'}
                >
                  <input
                    required
                    readOnly={!creating}
                    className="mono"
                    value={draft.key}
                    onChange={(e) => setDraft({ ...draft, key: e.target.value })}
                  />
                </Field>
              </div>
              {children(draft, patch, base.definition)}
            </>
          )}
        </fieldset>
        {restriction && <Notice tone="warning">{restriction}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
      </form>
    </Dialog>
  )
}

// Keep large comparisons linear by folding only the common prefix and suffix.
export function RevisionDiff({ before, after }: { before: string; after: string }) {
  if (before === after) return <span className="muted small-text">Content is identical.</span>
  const left = before.split('\n')
  const right = after.split('\n')
  const n = Math.min(left.length, right.length)
  let start = 0
  let end = 0
  while (start < n && left[start] === right[start]) start++
  while (end < n - start && left[left.length - end - 1] === right[right.length - end - 1]) end++
  const removed = left.slice(start, left.length - end)
  const added = right.slice(start, right.length - end)
  return (
    <div className="agents-diff">
      <span className="muted small-text">Changes from line {start + 1}</span>
      <pre className="agents-code">
        {!!removed.length && <del>{removed.map((line) => '− ' + line).join('\n')}</del>}
        {!!added.length && <ins>{added.map((line) => '+ ' + line).join('\n')}</ins>}
      </pre>
    </div>
  )
}
