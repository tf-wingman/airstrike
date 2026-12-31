import { useMemo, useState } from 'react'
import { ArrowDownAZ, ArrowUpAZ, ChevronLeft, ChevronRight, Grid2x2, Table2 } from 'lucide-react'
import { JsonLiteral } from '../theme/JsonLiteral'
import type { Variant } from './records'
import { dimensions, entry, filterVariants, literal, matrix } from './variants'
import './variants.css'

interface Props {
  variants: Variant[]
  selected: string
  onSelect: (id: string) => void
  filters: Record<string, string>
  onFilter: (filters: Record<string, string>) => void
}

type Selection = Pick<Props, 'selected' | 'onSelect'>

export function VariantChooser({ variants, selected, onSelect, filters, onFilter }: Props) {
  const inputs = useMemo(() => dimensions(variants, 'inputs'), [variants])
  const outputs = useMemo(() => dimensions(variants, 'expected').filter(d => d.values.length > 1), [variants])
  const [asGrid, setGrid] = useState(false)
  const [ascending, setAscending] = useState<boolean>()
  const [axes, setAxes] = useState<string[]>([])
  const varying = inputs.filter(d => d.values.length > 1)
  const names = [...new Set([...varying, ...inputs].map(d => d.name))]
  const [row, column] = axes.length ? axes : names
  const grid = asGrid && names.length > 1
  const visible = filterVariants(variants, filters)
  if (ascending !== undefined) {
    visible.sort((a, b) => (ascending ? 1 : -1) * a.id.localeCompare(b.id, 'en', { numeric: true }))
  }
  const filtered = Object.keys(filters).length > 0
  const hasSetup = new Set(variants.map(v => v.setup ?? '')).size > 1

  function axis(label: string, name: string, other: string) {
    return <label className="field">{label}
      <select value={name} onChange={event => {
        const next = event.target.value
        const pair = [next, next === other ? name : other]
        setAxes(label === 'Row' ? pair : pair.reverse())
      }}>
        {names.map(key => <option key={key}>{key}</option>)}
      </select>
    </label>
  }

  return <section className="suite-variants stack" aria-label="Variants">
    <div className="row">
      <h2>Variants <span className="muted">{filtered && visible.length + ' of '}{variants.length}</span></h2>
      {names.length > 1 && <div className="actions" role="group" aria-label="Variant view">
        <button className={grid ? 'small ghost' : 'small selected'} aria-pressed={!grid} onClick={() => setGrid(false)}><Table2/>Table</button>
        <button className={grid ? 'small selected' : 'small ghost'} aria-pressed={grid} onClick={() => setGrid(true)}><Grid2x2/>Matrix</button>
      </div>}
    </div>
    {(grid || filtered) && <div className="row suite-axes">
      {grid && <>{axis('Row', row, column)}{axis('Column', column, row)}</>}
      {varying.filter(d => (grid && d.name !== row && d.name !== column) || Object.hasOwn(filters, d.name)).map(d =>
        <label className="field" key={d.name}>Filter {d.name}
          <select value={Object.hasOwn(filters, d.name) ? filters[d.name] : ''} onChange={event => {
            const next = { ...filters }
            if (event.target.value) next[d.name] = event.target.value
            else delete next[d.name]
            onFilter(next)
          }}>
            <option value="">All</option>
            {d.values.map(value => <option key={value} value={value}>{value}</option>)}
          </select>
        </label>)}
      {filtered && <button className="link" onClick={() => onFilter({})}>Clear filters</button>}
    </div>}
    {grid
      ? <VariantMatrix key={JSON.stringify([axes, filters])} row={row} column={column} variants={visible} selected={selected} onSelect={onSelect}/>
      : visible.length > 0 && <div className="table-wrap">
        <table aria-label="Variant differences">
          <thead><tr>
            <th scope="col" aria-sort={ascending === undefined ? 'none' : ascending ? 'ascending' : 'descending'}>
              <button className="ghost small" onClick={() => setAscending(!ascending)}>Variant {ascending === false ? <ArrowUpAZ/> : <ArrowDownAZ/>}</button>
            </th>
            {varying.map(d => <th scope="col" key={d.name}>{d.name}</th>)}
            {outputs.map(d => <th scope="col" key={d.name}>Expected {d.name}</th>)}
            {hasSetup && <th scope="col">Extra setup</th>}
          </tr></thead>
          <tbody>{visible.map(v => <tr key={v.id} className={v.id === selected ? 'selected' : ''}>
            <th scope="row">
              <button className="link" aria-pressed={v.id === selected} onClick={() => onSelect(v.id)}>{v.id}</button>
              {v.required === false && ' · Optional'}
            </th>
            {varying.map(d => <td key={d.name}><JsonLiteral>{literal(entry(v.inputs, d.name))}</JsonLiteral></td>)}
            {outputs.map(d => <td key={d.name}><JsonLiteral>{literal(entry(v.expected, d.name))}</JsonLiteral></td>)}
            {hasSetup && <td>{v.setup || '—'}</td>}
          </tr>)}</tbody>
        </table>
      </div>}
    {filtered && !visible.some(v => v.id === selected) &&
      <p role="status">The filters exclude the selected variant. Its details remain open below.</p>}
  </section>
}

function VariantMatrix({ variants, row, column, selected, onSelect }: Selection & {
  variants: Variant[], row: string, column: string
}) {
  const [start, setStart] = useState(0)
  const grid = matrix(variants, row, column)
  // Limit the number of blank cells rendered for sparse high-cardinality axes.
  const size = 12
  const columns = grid.columns.slice(start, start + size)
  if (!variants.length) return null
  return <div>
    <div className="table-wrap">
      <table aria-label={row + ' by ' + column} className="suite-matrix">
        <thead><tr><th scope="col">{row} ↓<br/>{column} →</th>
          {columns.map(c => <th scope="col" key={c}><JsonLiteral>{c}</JsonLiteral></th>)}
        </tr></thead>
        <tbody>{grid.rows.map(r => <tr key={r}>
          <th scope="row"><JsonLiteral>{r}</JsonLiteral></th>
          {columns.map(c => {
            const cell = grid.cells.get(r)?.get(c)
            return <td key={c}>
              {!cell && '—'}
              {cell && cell.length > 1 && <strong>{cell.length} variants</strong>}
              {cell?.map(v => <button key={v.id} aria-pressed={selected === v.id}
                className={selected === v.id ? 'selected' : 'ghost'} onClick={() => onSelect(v.id)}>
                <strong>{v.id}{v.required === false && ' · Optional'}</strong>
                {Object.entries(v.expected ?? {}).map(([name, value]) =>
                  <span key={name}>{name} <JsonLiteral>{literal(value)}</JsonLiteral></span>)}
              </button>)}
            </td>
          })}
        </tr>)}</tbody>
      </table>
    </div>
    <div className="row suite-grid-footer">
      <span className="muted">— No variant defined for this combination in the current view.</span>
      {grid.columns.length > size && <div className="actions">
        <button className="icon-button small" aria-label="Previous columns" disabled={!start} onClick={() => setStart(start - size)}><ChevronLeft/></button>
        Columns {start + 1}–{start + columns.length} of {grid.columns.length}
        <button className="icon-button small" aria-label="Next columns" disabled={start + size >= grid.columns.length} onClick={() => setStart(start + size)}><ChevronRight/></button>
      </div>}
    </div>
  </div>
}
