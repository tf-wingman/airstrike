import { useState } from 'react'
import type {
  CellExpectation as Expectation,
  Definition,
  MatrixCellEdit,
  SpecMatrix,
} from '../../generated'
import { Button, Field } from '../../ui'
import { resolveCell } from './links'
import { expectedAt, localCell, sameConfig } from './product'
import type { Selection } from './projection'

function equal(a?: Expectation, b?: Expectation) {
  return (
    a?.text === b?.text && JSON.stringify(a?.behaviors ?? []) === JSON.stringify(b?.behaviors ?? [])
  )
}

export function CellExpectation({
  base,
  definition,
  selection,
  pending = [],
  change,
}: {
  base: SpecMatrix
  definition: Definition
  selection: Selection
  pending?: MatrixCellEdit[]
  change?: (edits: MatrixCellEdit[]) => void
}) {
  // An in-progress phrase can temporarily equal the inherited text. The
  // saved edit is then empty, but the next keystroke must extend the phrase.
  const [typing, setTyping] = useState<string>()
  const cell = resolveCell(definition, base, selection)
  if (!cell || !base.product) return null
  const { index, column } = cell
  const row = base.variants[index]
  const config = row.config
  const saved = expectedAt(base, index, column)
  const inherited = base.product.columns?.[column]?.expected
  const local = localCell(base, config, column)?.expected
  const match = (e: MatrixCellEdit) => e.column === column && sameConfig(e.config, config)
  const edit = pending.find(match)
  const current = edit ? (edit.reset_expected ? inherited : edit.expected) : saved
  const custom = edit ? !edit.reset_expected : !!local
  const mapped = current?.behaviors ?? []
  const candidates = definition.behaviors.filter(
    (b) => column === 'action:' + b.action || column === 'behavior:' + b.key,
  )
  function update(text: string, behaviors: string[]) {
    const value = text.trim() || behaviors.length ? { text, behaviors } : undefined
    const expected = equal(value, inherited) ? undefined : value
    const next = pending.filter((e) => !match(e))
    if (!equal(expected, local))
      next.push({
        matrix: base.key,
        config,
        column,
        from: row.cells[column] ?? null,
        expected,
        reset_expected: !expected,
      })
    change?.(next)
  }
  if (!change)
    return current ? (
      <section className="cell-expectation">
        <strong>{custom ? 'Cell expectation' : 'Column expectation'}</strong>
        {current.text && <p>{current.text}</p>}
        {mapped.length > 0 && <small>Assertions · {mapped.join(', ')}</small>}
      </section>
    ) : null
  return (
    <section className="cell-expectation">
      <Field label="Expected behavior for this cell">
        <textarea
          rows={2}
          placeholder={inherited?.text || 'Inherit the shared expectation'}
          value={typing ?? (custom ? (current?.text ?? '') : '')}
          onChange={(e) => {
            setTyping(e.target.value)
            update(e.target.value, [])
          }}
          onBlur={() => setTyping(undefined)}
        />
      </Field>
      <div className="toolbar">
        <span className="muted small-text">
          {custom ? 'This cell only' : inherited ? 'Inherited from column' : 'Uses shared rules'}
        </span>
        {custom && (
          <Button small variant="quiet" onClick={() => update('', [])}>
            Use default
          </Button>
        )}
      </div>
      {current && !mapped.length && (
        <span className="small-text">This cell needs an assertion before it can pass.</span>
      )}
      {candidates.length > 0 && (
        <details>
          <summary>
            {mapped.length ? 'Linked assertions · ' + mapped.length : 'Link an assertion'}
          </summary>
          <div className="cell-assertions">
            {candidates.map((rule) => (
              <label key={rule.key} className="row">
                <input
                  type="checkbox"
                  checked={mapped.includes(rule.key)}
                  onChange={(e) =>
                    update(
                      current?.text ?? '',
                      e.target.checked
                        ? [...mapped, rule.key]
                        : mapped.filter((k) => k !== rule.key),
                    )
                  }
                />
                {rule.name || rule.key}
              </label>
            ))}
          </div>
        </details>
      )}
    </section>
  )
}
