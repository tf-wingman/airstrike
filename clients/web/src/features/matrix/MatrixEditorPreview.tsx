import { useState, type FormEvent } from 'react'
import { CheckSquare, Plus, Square, X } from 'lucide-react'
import type { CellIntent, MatrixVariant } from '../../generated'
import { Button, Field, IconButton, Notice } from '../../ui'
import { count, usePage } from '../resources/shared'
import { columnNames, type Draft } from './MatrixEditorColumns'
import { dimensionsFor, generateVariants, type VariantPreview } from './generation'

type Configuration = MatrixVariant['config']
const labels = {
  required: 'Ticked',
  off: 'Unticked',
  not_applicable: 'Inapplicable',
}

export function Decision({ intent }: { intent?: CellIntent }) {
  const label = intent ? labels[intent] : 'Undecided'
  return (
    <span className="matrix-preview-mark" title={label}>
      <span className="sr-only">{label}</span>
      {intent === 'required' ? (
        <CheckSquare color="var(--accent-ink)" size={16} aria-hidden />
      ) : intent === 'off' ? (
        <Square size={16} aria-hidden />
      ) : (
        <span aria-hidden>{intent === 'not_applicable' ? '—' : '?'}</span>
      )}
    </span>
  )
}

function ManualRow({
  draft,
  rows,
  add,
}: {
  draft: Draft
  rows: MatrixVariant[]
  add: (row: Configuration) => void
}) {
  const [error, setError] = useState('')
  const { matrix, catalog } = draft
  const axes = dimensionsFor(matrix, catalog)
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const data = new FormData(event.currentTarget)
    const config = Object.fromEntries(axes.map(({ key }) => [key, String(data.get('axis:' + key))]))
    if (rows.some((row) => axes.every(({ key }) => row.config[key] === config[key])))
      return setError('That configuration is already in the table.')
    const preview = generateVariants(matrix, catalog, undefined, [config], 'undecided')
    for (const rule of preview.skipped.keys())
      return setError('Invalid combination. ' + rule.reason)
    if (!preview.variants.length) return setError('No supported combination matches this row.')
    setError('')
    add(config)
  }
  return (
    <form onSubmit={submit} className="matrix-manual-row">
      {axes.map(({ name, key, values }) => (
        <Field key={key} label={name || key}>
          <select name={'axis:' + key} onChange={() => setError('')}>
            {values.map((value) => (
              <option key={value} value={value}>
                {value}
              </option>
            ))}
          </select>
        </Field>
      ))}
      <Button icon={Plus} type="submit" disabled={!axes.length && rows.length > 0}>
        Add configuration
      </Button>
      {error && (
        <div className="field-error" role="alert">
          {error}
        </div>
      )}
    </form>
  )
}

export function MatrixEditorPreview({
  draft,
  preview,
  manual,
  choose,
}: {
  draft: Draft
  preview: VariantPreview
  manual: boolean
  choose: (rows: Configuration[]) => void
}) {
  const { matrix, catalog } = draft
  const { variants, unsupported, skipped, conflicts, removedDecisions, added, removed } = preview
  const rows = usePage(variants, 'Configurations', 5)
  const columns = usePage(preview.columns, 'Columns', 20)
  const names = columnNames(catalog)
  const axes = dimensionsFor(matrix, catalog)
  return (
    <>
      {preview.unresolved.size > 0 ? (
        <Notice tone="danger">
          {Array.from(preview.unresolved, ([key, size]) => (
            <p key={key}>
              Keep {names.get(key)} grouped. No expected behavior matches {count(size, 'row')} with
              a ticked or unticked decision.
            </p>
          ))}
        </Notice>
      ) : draft.expanded?.size ? (
        <Notice>
          Saving splits the selected operations into expected behavior columns. Each decision
          carries over to matching columns. Expected behaviors added later need their own columns.
        </Notice>
      ) : null}
      {manual && (
        <ManualRow
          draft={draft}
          rows={variants}
          add={(row) => choose([...variants.map((v) => v.config), row])}
        />
      )}
      <div className="toolbar matrix-preview-counts">
        <span className="muted">Preview</span>
        <strong aria-live="polite">{count(variants.length, 'configuration')}</strong>
        {(added > 0 || removed > 0) && (
          <span className="muted small-text">
            {added.toLocaleString()} added · {removed.toLocaleString()} removed
          </span>
        )}
        {rows.controls}
      </div>
      {unsupported > 0n && (
        <span className="muted small-text">
          {unsupported.toLocaleString()}{' '}
          {unsupported === 1n ? 'combination falls' : 'combinations fall'} outside the supported
          profiles.
        </span>
      )}
      {skipped.size > 0 && (
        <details className="muted small-text">
          <summary>
            {[...skipped.values()].reduce((n, v) => n + v, 0n).toLocaleString()} omitted as invalid
          </summary>
          {[...skipped].map(([rule, size]) => (
            <p key={rule.key}>
              {size.toLocaleString()} · {rule.key} · {rule.reason}
            </p>
          ))}
        </details>
      )}
      {(conflicts > 0 || removedDecisions > 0) && (
        <Notice tone="warning">
          {conflicts > 0 &&
            `Conflicting decisions leave ${count(conflicts, 'merged cell')} undecided. `}
          {removedDecisions > 0 &&
            `Removed columns contain ${count(removedDecisions, 'saved decision')}.`}
        </Notice>
      )}
      {!!variants.length && (
        <div className="table-wrap matrix-preview-table">
          <table aria-label="Configuration preview">
            <thead>
              <tr>
                {axes.length ? (
                  axes.map((axis) => (
                    <th scope="col" key={axis.key}>
                      {axis.name || axis.key}
                    </th>
                  ))
                ) : (
                  <th scope="col">Configuration</th>
                )}
                {columns.visible.map((key) => (
                  <th className="matrix-preview-decision" scope="col" key={key}>
                    {names.get(key)}
                  </th>
                ))}
                <th scope="col">
                  <span className="sr-only">Remove</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {rows.visible.map(({ config, cells }, i) => (
                <tr key={rows.start + i}>
                  {axes.length ? (
                    axes.map(({ key }) => <td key={key}>{config[key]}</td>)
                  ) : (
                    <td>Base</td>
                  )}
                  {columns.visible.map((key) => (
                    <td className="matrix-preview-decision" key={key}>
                      <Decision intent={cells[key]} />
                    </td>
                  ))}
                  <td>
                    <IconButton
                      icon={X}
                      label={'Remove configuration ' + (rows.start + i + 1)}
                      small
                      onClick={() =>
                        choose(
                          variants
                            .filter((_, index) => index !== rows.start + i)
                            .map((v) => v.config),
                        )
                      }
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {columns.controls}
    </>
  )
}
