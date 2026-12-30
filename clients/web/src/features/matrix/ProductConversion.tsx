import { useEffect, useState } from 'react'
import type { MatrixProductPreview, ProductIntent, SpecMatrix } from '../../generated'
import { Button, Dialog, Field, Notice, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { count } from '../resources/shared'
import { updateEntries } from './declarations'

export function ProductConversion({ matrix, close }: { matrix: SpecMatrix; close: () => void }) {
  const { api, snapshot, revision, saveDefinition, canWrite, stale } = useWorkspace()
  const [base] = useState(() => ({ revision, matrix, definition: snapshot.definition }))
  const [intent, choose] = useState<ProductIntent>('undecided')
  const [preview, display] = useState<MatrixProductPreview>()
  const [failure, fail] = useState('')
  const [busy, setBusy] = useState(false)
  const current = base.revision === revision && canWrite && !stale
  const reviewed = preview?.matrix.product?.default === intent ? preview : undefined
  useEffect(() => {
    if (!current) return
    const controller = new AbortController()
    const { signal } = controller
    async function load() {
      try {
        const result = await api.previewProduct(
          { revision: base.revision, matrix: base.matrix.key, default: intent },
          signal,
        )
        if (
          result.revision !== base.revision ||
          result.matrix.key !== base.matrix.key ||
          result.matrix.product?.default !== intent
        )
          throw new Error('The preview does not match the selected matrix and default.')
        if (!signal.aborted) display(result)
      } catch (error) {
        if (!signal.aborted) fail(errorMessage(error))
      }
    }
    void load()
    return () => controller.abort()
  }, [api, base, current, intent])

  async function save() {
    if (!reviewed || busy || !current) return
    setBusy(true)
    try {
      const matrices = updateEntries(
        base.definition.matrices ?? [],
        base.matrix.key,
        reviewed.matrix,
      )
      await saveDefinition(
        { ...base.definition, matrices },
        'Use all combinations in ' + base.matrix.key,
        base.revision,
      )
      close()
    } catch (error) {
      fail(errorMessage(error))
      setBusy(false)
    }
  }

  const exceptions = reviewed?.matrix.product?.overrides?.length ?? 0
  return (
    <Dialog
      title="Use all combinations"
      description={base.matrix.name + ' · Revision ' + base.revision}
      busy={busy}
      onClose={close}
      footer={
        <>
          <Button disabled={busy} onClick={close}>
            Cancel
          </Button>
          <Button
            variant="primary"
            disabled={!current || !reviewed || !!failure}
            busy={busy}
            onClick={save}
          >
            Save changes
          </Button>
        </>
      }
    >
      <div className="stack">
        <p>
          Keep every existing decision. Include every combination allowed by the selected values and
          supported profiles.
        </p>
        <Field
          label="Default coverage"
          hint="Applies to additional combinations and future values."
        >
          <select
            value={intent}
            disabled={busy || !current}
            onChange={(e) => {
              fail('')
              display(undefined)
              choose(e.target.value as ProductIntent)
            }}
          >
            <option value="undecided">Undecided</option>
            <option value="off">Unticked</option>
            <option value="required">Ticked</option>
          </select>
        </Field>
        {!current ? (
          <Notice tone="warning">Reopen the current matrix to review this change.</Notice>
        ) : failure ? (
          <Notice tone="danger">{failure}</Notice>
        ) : !reviewed ? (
          <p role="status">Checking combinations…</p>
        ) : (
          <div className="stack" aria-live="polite">
            <strong>
              {count(reviewed.totals.rows, 'configuration')} ·{' '}
              {count(reviewed.totals.required, 'required cell')}
            </strong>
            <span>
              {count(base.matrix.variants.length, 'picked row')} kept ·{' '}
              {reviewed.added.toLocaleString()} added
            </span>
            <span className="muted">
              {exceptions
                ? count(exceptions, 'row') +
                  (exceptions === 1 ? ' differs' : ' differ') +
                  ' from the default.'
                : 'All cells inherit the default.'}
            </span>
            {intent === 'required' && reviewed.added > 0 && (
              <Notice tone="warning">Every new combination will be ticked.</Notice>
            )}
          </div>
        )}
      </div>
    </Dialog>
  )
}
