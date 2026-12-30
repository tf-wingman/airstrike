import { useEffect, useId, useMemo, useRef, useState, type FormEvent } from 'react'
import { Archive } from 'lucide-react'
import type { MatrixPage, MatrixVariant, ProductIntent, SpecMatrix } from '../../generated'
import { Button, Dialog, Field, Notice, errorMessage, humanize } from '../../ui'
import { useWorkspace } from '../../workspace'
import { count } from '../resources/shared'
import { keyPattern, suggestKey, updateEntries } from './declarations'
import { generateVariants, type Fill, type VariantPreview } from './generation'
import {
  MatrixEditorColumns,
  selectedCatalog,
  type ColumnKind,
  type Draft,
} from './MatrixEditorColumns'
import { MatrixEditorPreview } from './MatrixEditorPreview'
import { MatrixProfiles } from './MatrixProfiles'
import { ProductPreview, useProductPreview } from './ProductPreview'

const empty: SpecMatrix = {
  key: '',
  name: '',
  description: '',
  dimensions: [],
  values: {},
  columns: [],
  variants: [],
}

export function MatrixEditor({
  matrix,
  onClose,
  onSaved,
}: {
  matrix?: SpecMatrix
  onClose: () => void
  onSaved: (key: string) => void
}) {
  const { snapshot, revision, canWrite, stale, saveDefinition } = useWorkspace()
  const [base] = useState(() => ({ definition: snapshot.definition, revision, matrix }))
  const original = base.matrix
  const [draft, setDraft] = useState<Draft>({ matrix: original ?? empty, catalog: base.definition })
  const [name, setName] = useState(original?.name ?? '')
  const [key, setKey] = useState(original?.key)
  const [description, setDescription] = useState(original?.description ?? '')
  const [adding, setAdding] = useState<ColumnKind>()
  const [auto, setAuto] = useState(!original || !!original.product)
  const product = auto && (!original || !!original.product)
  const [defaultIntent, setDefaultIntent] = useState<ProductIntent>(
    original?.product?.default ?? 'undecided',
  )
  const [rows, setRows] = useState<MatrixVariant['config'][]>(
    () => original?.variants.map((v) => v.config) ?? [],
  )
  const [selectedFill, setFill] = useState<Fill>()
  const fill = selectedFill ?? (original && auto ? 'off' : 'undecided')
  const [retiring, setRetiring] = useState(false)
  const [disableCases, setDisableCases] = useState(false)
  const [confirmed, setConfirmed] = useState<VariantPreview | MatrixPage>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const formId = useId()
  const editor = useRef<HTMLFieldSetElement>(null)
  const nameInput = useRef<HTMLInputElement>(null)
  const variants = useRef<HTMLElement>(null)
  const confirmation = useRef<HTMLInputElement>(null)
  const matrices = base.definition.matrices ?? []
  const activeCases = base.definition.cases.filter((item) => !item.disabled)
  const lastWithCases = matrices.length === 1 && !!activeCases.length
  const unavailable = stale
    ? 'Reconnect to edit this matrix.'
    : !canWrite
      ? 'Editing requires operator access on an active target.'
      : revision !== base.revision
        ? 'This target changed. Reopen the latest revision before saving.'
        : ''

  const proposed = useMemo<SpecMatrix | undefined>(
    () =>
      product
        ? {
            ...draft.matrix,
            name: name.trim(),
            key: key ?? suggestKey(name),
            description,
            product: { ...draft.matrix.product, default: defaultIntent },
            variants: [],
            origin: 'manual',
          }
        : undefined,
    [product, draft.matrix, name, key, description, defaultIntent],
  )
  const compact = useProductPreview(base.definition, base.revision, original, draft, proposed)
  const result = useMemo(() => {
    if (product) return {}
    try {
      return {
        preview: generateVariants(
          draft.matrix,
          draft.catalog,
          original,
          auto ? null : rows,
          fill,
          draft.expanded,
        ),
      }
    } catch (err) {
      return { failure: errorMessage(err) }
    }
  }, [draft, original, auto, rows, fill, product])
  const preview = result.preview
  const reviewed = product ? compact.page : preview
  const lossy = product
    ? !!compact.page && compact.removed > 0
    : preview && !!(preview.removed || preview.removedDecisions || preview.conflicts)
  const invalid = product ? !compact.page?.total : !preview || !!preview.unresolved.size
  const review = invalid || (lossy && confirmed !== reviewed)
  const blocked = unavailable || (retiring ? lastWithCases && !disableCases : !!adding || review)

  function regenerate(next: Draft) {
    setDraft(next)
    setAuto(true)
    // A broader dimension selection should never opt new rows into a run.
    if (!product && selectedFill === undefined) setFill('off')
  }

  function pick(configs: MatrixVariant['config'][]) {
    setRows(configs)
    if (auto) setFill(fill)
    setAuto(false)
  }

  // The native dialog moves focus when it opens, after the input mounts.
  useEffect(() => {
    nameInput.current?.focus({ preventScroll: true })
  }, [])

  useEffect(() => {
    if (error || unavailable)
      editor.current?.lastElementChild?.scrollIntoView?.({ block: 'nearest' })
  }, [error, unavailable])

  async function save(event: FormEvent) {
    event.preventDefault()
    if (busy || blocked) return
    setError('')
    setBusy(true)
    try {
      if (retiring && original) {
        const next = { ...base.definition, matrices: updateEntries(matrices, original.key, null) }
        if (lastWithCases) next.cases = next.cases.map((item) => ({ ...item, disabled: true }))
        await saveDefinition(
          next,
          'Retire matrix ' + original.key + (lastWithCases ? ' and disable remaining cases' : ''),
          base.revision,
        )
        if (editor.current?.isConnected) onSaved('')
      } else if (proposed && compact.definition) {
        await saveDefinition(
          compact.definition,
          (original ? 'Edit' : 'Create') + ' matrix ' + proposed.key,
          base.revision,
        )
        if (editor.current?.isConnected) onSaved(proposed.key)
      } else if (preview) {
        if (!name.trim()) throw new Error('Enter a matrix name.')
        const item: SpecMatrix = {
          ...draft.matrix,
          name: name.trim(),
          key: key ?? suggestKey(name),
          description,
          columns: preview.columns,
          variants: preview.variants,
          origin: 'manual',
        }
        const next = selectedCatalog(base.definition, { ...draft, matrix: item })
        next.matrices = updateEntries(matrices, original?.key, item)
        await saveDefinition(
          next,
          (original ? 'Edit' : 'Create') + ' matrix ' + item.key,
          base.revision,
        )
        if (editor.current?.isConnected) onSaved(item.key)
      }
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog
      wide={!retiring}
      title={retiring ? 'Retire matrix' : original ? 'Edit matrix' : 'Create matrix'}
      description={`Revision ${base.revision} · Changes apply to future plans.`}
      busy={busy}
      onClose={onClose}
      footer={
        <>
          {original && !retiring && (
            <Button
              className="matrix-retire"
              variant="quiet"
              icon={Archive}
              disabled={busy || !!unavailable}
              onClick={() => {
                setError('')
                setRetiring(true)
              }}
            >
              Retire
            </Button>
          )}
          {!retiring && !unavailable && !adding && review && (
            <Button
              variant="quiet"
              onClick={() => {
                const field = invalid ? variants.current : confirmation.current
                field?.focus({ preventScroll: true })
                field?.scrollIntoView?.({ block: invalid ? 'start' : 'center' })
              }}
            >
              {invalid ? 'Review issue' : 'Review changes'}
            </Button>
          )}
          <Button
            disabled={busy}
            onClick={() => {
              if (!retiring) return onClose()
              setError('')
              setRetiring(false)
              setDisableCases(false)
            }}
          >
            {retiring ? 'Back' : 'Cancel'}
          </Button>
          <Button
            type="submit"
            form={formId}
            disabled={!!blocked}
            busy={busy}
            variant={retiring ? 'danger' : 'primary'}
          >
            {retiring ? 'Retire matrix' : original ? 'Save changes' : 'Create matrix'}
          </Button>
        </>
      }
    >
      <fieldset ref={editor} disabled={busy || !!unavailable} className="matrix-editor stack">
        {retiring && original ? (
          <form className="stack" id={formId} onSubmit={save}>
            <p>
              Remove <strong>{original.name || original.key}</strong> and its{' '}
              {original.product
                ? 'combination rules and cell overrides'
                : count(original.variants.length, 'configuration')}{' '}
              from this target? Earlier revisions and results remain available.
            </p>
            {lastWithCases && (
              <>
                <Notice tone="warning">
                  This is the last matrix. Without it, enabled cases would run across the target's
                  shared parameters.
                </Notice>
                <label className="matrix-confirm">
                  <input
                    type="checkbox"
                    checked={disableCases}
                    onChange={(e) => setDisableCases(e.target.checked)}
                  />
                  Disable {count(activeCases.length, 'enabled case')} when retiring this matrix
                </label>
              </>
            )}
          </form>
        ) : (
          <>
            <form id={formId} onSubmit={save} className="matrix-form-pair matrix-identity">
              <Field label="Matrix name">
                <input
                  ref={nameInput}
                  required
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="Document editing"
                />
              </Field>
              <Field label="Matrix key">
                <input
                  className="mono"
                  readOnly={!!original}
                  maxLength={64}
                  required
                  pattern={keyPattern}
                  value={key ?? suggestKey(name)}
                  onChange={(e) => setKey(e.target.value)}
                  placeholder="document-editing"
                />
              </Field>
              <Field label="Purpose">
                <input
                  value={description}
                  onChange={(e) => setDescription(e.target.value)}
                  placeholder="What does this matrix cover?"
                />
              </Field>
            </form>
            {original?.origin && original.origin !== 'manual' && (
              <Notice>
                {humanize(original.origin)} matrix. Saving these changes sets the origin to Manual.
              </Notice>
            )}
            {!matrices.length && !!activeCases.length && (
              <Notice tone="warning">
                Once the first matrix is saved, future plans use only ticked requirements. Review
                coverage for {count(activeCases.length, 'enabled case')}.
              </Notice>
            )}
            <MatrixEditorColumns
              draft={draft}
              onChange={setDraft}
              regenerate={regenerate}
              picked={!auto}
              product={product}
              rowCount={compact.page?.total ?? preview?.variants.length}
              adding={adding}
              setAdding={setAdding}
            />
            <MatrixProfiles
              draft={draft}
              change={(profiles, rebuild) => {
                const next = { ...draft, matrix: { ...draft.matrix, profiles } }
                if (rebuild) regenerate(next)
                else setDraft(next)
              }}
            />
            <section
              ref={variants}
              tabIndex={-1}
              className="matrix-preview stack"
              aria-label="Configurations"
            >
              <div className="toolbar">
                <div
                  className="row matrix-generation"
                  role="group"
                  aria-label="Configuration source"
                >
                  <Button small aria-pressed={auto} onClick={() => setAuto(true)}>
                    {original && !original.product ? 'Generate configurations' : 'All combinations'}
                  </Button>
                  {!original?.product && (
                    <Button
                      small
                      aria-pressed={!auto}
                      onClick={() => {
                        if (auto) pick(preview?.variants.map((v) => v.config) ?? rows)
                      }}
                    >
                      Pick rows
                    </Button>
                  )}
                </div>
                {product ? (
                  <label className="row small-text">
                    Default coverage
                    <select
                      value={defaultIntent}
                      onChange={(e) => setDefaultIntent(e.target.value as ProductIntent)}
                    >
                      <option value="undecided">Undecided</option>
                      <option value="required">Ticked</option>
                      <option value="off">Unticked</option>
                      <option value="not_applicable">Not applicable</option>
                    </select>
                  </label>
                ) : (
                  <label className="row small-text">
                    New cells
                    <select value={fill} onChange={(e) => setFill(e.target.value as Fill)}>
                      <option value="undecided">Undecided</option>
                      <option value="required">Ticked</option>
                      <option value="off">Unticked</option>
                    </select>
                  </label>
                )}
              </div>
              {product && (
                <p className="muted small-text">
                  All supported combinations inherit the default. Column and cell overrides take
                  precedence.
                </p>
              )}
              {original &&
                auto &&
                preview &&
                preview.added > 0 &&
                !draft.matrix.profiles?.length && (
                  <Notice tone="warning">
                    Review compatibility for {count(preview.added, 'new configuration')}. Generation
                    skips only combinations marked invalid.
                  </Notice>
                )}
              {auto && preview && !preview.variants.length && (
                <Notice tone="warning">
                  No supported combinations match these values. Try a different selection.
                </Notice>
              )}
              {product ? (
                <ProductPreview draft={draft} result={compact} />
              ) : preview ? (
                <MatrixEditorPreview draft={draft} preview={preview} manual={!auto} choose={pick} />
              ) : (
                <>
                  <Notice tone="danger">{result.failure}</Notice>
                  {!auto && rows.length > 0 && (
                    <div>
                      <Button small onClick={() => setRows([])}>
                        Pick rows from scratch
                      </Button>
                    </div>
                  )}
                </>
              )}
              {lossy && (
                <label className="matrix-confirm">
                  <input
                    ref={confirmation}
                    type="checkbox"
                    checked={confirmed === reviewed}
                    onChange={(e) => setConfirmed(e.target.checked ? reviewed : undefined)}
                  />
                  Apply the changes to existing rows and decisions
                </label>
              )}
            </section>
          </>
        )}
        {unavailable && !busy && <Notice tone="warning">{unavailable}</Notice>}
        {error && <Notice tone="danger">{error}</Notice>}
      </fieldset>
    </Dialog>
  )
}
