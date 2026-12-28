import { useEffect, useRef } from 'react'
import { Layers } from 'lucide-react'
import type { ConfigurationSlice } from '../../generated'
import { Button, Field } from '../../ui'
import { maxRows, maxNumber } from './scope'

export function SliceFields({
  slice,
  pairwise,
  change,
}: {
  slice?: ConfigurationSlice
  pairwise: boolean
  change: (slice?: ConfigurationSlice) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const enabled = !!slice
  useEffect(() => {
    if (!enabled || !input.current) return
    // A truncated preview can open this control inside the collapsed filters.
    const panel = input.current.closest('details')
    if (panel) panel.open = true
    input.current.focus()
  }, [enabled])
  if (!slice)
    return (
      <div className="toolbar">
        <Button
          small
          icon={Layers}
          disabled={pairwise}
          onClick={() => change({ number: 1, rows: 64 })}
        >
          Use a configuration slice
        </Button>
        <span className="muted small-text">
          {pairwise
            ? 'Pairwise coverage needs the whole filtered grid.'
            : 'Run one part of a large configuration grid.'}
        </span>
      </div>
    )
  return (
    <div className="launch-slice">
      <div className="spread">
        <strong>One configuration slice</strong>
        <Button small onClick={() => change()}>
          Preview all matching rows
        </Button>
      </div>
      <p className="muted small-text">
        A row is one combination of dimension values after Campaign, Host and dimension filters. A
        row can produce zero or more jobs. Each run starts one slice.
      </p>
      <div className="launch-slice-inputs">
        <Field label="Slice number" hint="Starts at 1">
          <input
            ref={input}
            type="number"
            inputMode="numeric"
            min={1}
            max={maxNumber}
            step={1}
            required
            value={Number.isNaN(slice.number) ? '' : slice.number}
            onChange={(e) => change({ ...slice, number: e.currentTarget.valueAsNumber })}
          />
        </Field>
        <Field label="Rows per slice" hint="1 to 16,384">
          <input
            type="number"
            inputMode="numeric"
            min={1}
            max={maxRows}
            step={1}
            required
            value={Number.isNaN(slice.rows) ? '' : slice.rows}
            onChange={(e) => change({ ...slice, rows: e.currentTarget.valueAsNumber })}
          />
        </Field>
      </div>
    </div>
  )
}
