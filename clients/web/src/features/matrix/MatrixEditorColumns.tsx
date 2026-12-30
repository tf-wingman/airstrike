import { useState, type FormEvent } from 'react'
import { ChevronDown, ChevronUp, Plus, X } from 'lucide-react'
import type { Behavior, Definition, Dimension, SpecMatrix } from '../../generated'
import { Button, Field, IconButton, Notice, humanize } from '../../ui'
import { count, usePage } from '../resources/shared'
import { blankEntries, keyPattern, newBehavior, sections, suggestKey } from './declarations'
import './matrix-editor.css'

export type Draft = {
  matrix: SpecMatrix
  catalog: Definition
  expanded?: ReadonlyMap<string, Behavior[]>
}
const columnLabel = {
  dimension: sections.dimensions,
  action: sections.actions,
  behavior: sections.behaviors,
}
export type ColumnKind = keyof typeof columnLabel

// Only save inline declarations that survived the draft. A removed action
// can still be the parent of an individually selected behavior.
export function selectedCatalog(base: Definition, { matrix, catalog }: Draft) {
  const selected = new Set(matrix.columns)
  const behaviors = catalog.behaviors.filter(
    (entry, index) => index < base.behaviors.length || selected.has('behavior:' + entry.key),
  )
  const parents = new Set(behaviors.map((behavior) => behavior.action))
  return {
    ...base,
    behaviors,
    actions: catalog.actions.filter(
      (entry, index) =>
        index < base.actions.length ||
        parents.has(entry.key) ||
        selected.has('action:' + entry.key),
    ),
    dimensions: catalog.dimensions.filter(
      (entry, index) => index < base.dimensions.length || matrix.dimensions.includes(entry.key),
    ),
  }
}

export function columnNames(catalog: Definition) {
  const names = new Map<string, string>()
  for (const item of catalog.actions) names.set('action:' + item.key, item.name || item.key)
  for (const item of catalog.behaviors) names.set('behavior:' + item.key, item.name || item.key)
  return names
}

function ColumnPicker({
  kind,
  draft,
  onAdd,
  cancel,
}: {
  kind: ColumnKind
  draft: Draft
  onAdd: (draft: Draft) => void
  cancel: () => void
}) {
  const { matrix, catalog } = draft
  const library = {
    action: catalog.actions,
    behavior: catalog.behaviors,
    dimension: catalog.dimensions,
  }[kind]
  const selected = new Set(matrix.columns)
  const grouped = (key: string) => selected.has('action:' + key)
  const individual = new Set(
    catalog.behaviors.filter((b) => selected.has('behavior:' + b.key)).map((b) => b.action),
  )
  const available = library.filter((entry) => {
    if (kind === 'dimension') return !matrix.dimensions.includes(entry.key)
    if (selected.has(kind + ':' + entry.key)) return false
    return 'action' in entry ? !grouped(entry.action) : !individual.has(entry.key)
  })
  const [source, setSource] = useState(available.length ? '' : '+')
  const [name, setName] = useState('')
  const [key, setKey] = useState<string>()
  const [values, setValues] = useState('')
  const [parent, setParent] = useState('')
  const [error, setError] = useState('')
  const entry = { key: key ?? suggestKey(name), name: name.trim() }
  const parents = catalog.actions.filter((action) => !grouped(action.key))
  const unavailable = kind === 'behavior' && !parents.length

  function add(event: FormEvent) {
    event.preventDefault()
    let next = catalog
    if (source === '+') {
      if (!entry.name) return setError('Enter a name.')
      if (library.some((item) => item.key === entry.key))
        return setError('That key is in use. Choose a different key or reuse the existing entry.')
      if (kind === 'dimension') {
        const items = values
          .split(/[\n,]/)
          .map((s) => s.trim())
          .filter(Boolean)
        if (!items.length || new Set(items).size !== items.length)
          return setError('Enter distinct values for this parameter.')
        if (items.length > 1024) return setError('Enter up to 1,024 values for this parameter.')
        const encoder = new TextEncoder()
        if (items.some((value) => /\p{Cc}/u.test(value) || encoder.encode(value).length > 1024))
          return setError('Use up to 1,024 UTF-8 bytes per value and remove control characters.')
        next = { ...catalog, dimensions: [...catalog.dimensions, { ...entry, values: items }] }
      } else if (kind === 'action') {
        next = { ...catalog, actions: [...catalog.actions, { ...blankEntries.actions, ...entry }] }
      } else {
        next = {
          ...catalog,
          behaviors: [
            ...catalog.behaviors,
            { ...newBehavior(parent), ...entry, expectation: 'unspecified' },
          ],
        }
      }
    }
    const id = source === '+' ? entry.key : source
    const change =
      kind === 'dimension'
        ? { dimensions: [...matrix.dimensions, id] }
        : { columns: [...matrix.columns, kind + ':' + id] }
    onAdd({ ...draft, catalog: next, matrix: { ...matrix, ...change } })
  }

  return (
    <form className="matrix-add-column stack" onSubmit={add}>
      {unavailable ? (
        <p className="muted">
          {catalog.actions.length
            ? 'All operations are grouped. Remove an operation column to select its individual expected behaviors.'
            : 'Define a parent operation before adding an expected behavior.'}
        </p>
      ) : (
        <>
          {available.length > 0 && (
            <Field label={'Choose ' + columnLabel[kind]}>
              <select
                autoFocus
                required
                value={source}
                onChange={(e) => {
                  setSource(e.target.value)
                  setError('')
                }}
              >
                <option value="">Select from this target…</option>
                <option value="+">+ Create new {columnLabel[kind]}</option>
                {available.map((item) => (
                  <option key={item.key} value={item.key}>
                    {item.name && item.name !== item.key ? item.name + ' · ' + item.key : item.key}
                  </option>
                ))}
              </select>
            </Field>
          )}
          {source === '+' && (
            <>
              <div className="matrix-form-pair">
                <Field label={humanize(columnLabel[kind]) + ' name'}>
                  <input
                    autoFocus
                    required
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                  />
                </Field>
                <Field label="Key">
                  <input
                    className="mono"
                    required
                    pattern={keyPattern}
                    maxLength={64}
                    value={entry.key}
                    onChange={(e) => setKey(e.target.value)}
                  />
                </Field>
              </div>
              {kind === 'dimension' && (
                <Field label="Values" hint="Separate values with commas or new lines.">
                  <textarea
                    rows={2}
                    required
                    value={values}
                    onChange={(e) => setValues(e.target.value)}
                  />
                </Field>
              )}
              {kind === 'behavior' && (
                <Field
                  label="Parent operation"
                  hint="Set the expectation in Expected behaviors after saving."
                >
                  <select required value={parent} onChange={(e) => setParent(e.target.value)}>
                    <option value="">Select an operation…</option>
                    {parents.map((item) => (
                      <option key={item.key} value={item.key}>
                        {item.name || item.key}
                      </option>
                    ))}
                  </select>
                </Field>
              )}
            </>
          )}
        </>
      )}
      {error && <Notice tone="danger">{error}</Notice>}
      <div className="row">
        <Button small variant="quiet" onClick={cancel}>
          Cancel {columnLabel[kind]}
        </Button>
        {!unavailable && (
          <Button small type="submit" disabled={!source}>
            Add to matrix
          </Button>
        )}
      </div>
    </form>
  )
}

function Values({
  dimension,
  subset,
  picked,
  set,
}: {
  dimension: Dimension
  subset?: string[]
  picked: boolean
  set: (values?: string[]) => void
}) {
  const { name, values, key } = dimension
  const active = new Set(subset ?? values)
  const [filter, setFilter] = useState('')
  const query = filter.trim().toLowerCase()
  const matches = query ? values.filter((value) => value.toLowerCase().includes(query)) : values
  const page = usePage(matches, 'Values', 40, query)
  return (
    <details className="matrix-values">
      <summary>
        {name || key}{' '}
        <span className="muted small-text">
          {subset ? `${active.size} of ${values.length}` : 'All ' + count(values.length, 'value')}
        </span>
      </summary>
      {values.length > 8 && (
        <input
          type="search"
          aria-label={'Filter ' + (name || key) + ' values'}
          placeholder="Filter values…"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
      )}
      <div className="matrix-options">
        {!matches.length && <span className="muted">No matching values</span>}
        {page.visible.map((value) => (
          <label key={value}>
            <input
              type="checkbox"
              checked={active.has(value)}
              disabled={active.size === 1 && active.has(value)}
              onChange={() => {
                if (active.has(value)) active.delete(value)
                else active.add(value)
                set(values.filter((v) => active.has(v)))
              }}
            />
            {value}
          </label>
        ))}
        {query && matches.length > 0 && (
          <Button
            small
            onClick={() => {
              set(matches)
              setFilter('')
            }}
          >
            Keep only {count(matches.length, 'match', 'matches')}
          </Button>
        )}
        {(subset || picked) && (
          <Button
            small
            variant="quiet"
            onClick={() => {
              set()
              setFilter('')
            }}
          >
            Use all values
          </Button>
        )}
      </div>
      {page.controls}
    </details>
  )
}

export function MatrixEditorColumns({
  draft,
  onChange,
  regenerate,
  picked = false,
  product = false,
  rowCount,
  adding,
  setAdding,
}: {
  draft: Draft
  onChange: (draft: Draft) => void
  regenerate?: (draft: Draft) => void
  picked?: boolean
  product?: boolean
  rowCount?: number
  adding?: ColumnKind
  setAdding: (kind?: ColumnKind) => void
}) {
  const { matrix, catalog } = draft
  const names = columnNames(catalog)
  const dimensions = new Map(catalog.dimensions.map((d) => [d.key, d]))
  const page = usePage(matrix.columns, 'Columns', 20)
  const groups = new Map<string, Behavior[]>()
  for (const rule of catalog.behaviors) {
    const key = 'action:' + rule.action
    const group = groups.get(key) ?? []
    group.push(rule)
    groups.set(key, group)
  }
  function patch(change: Partial<SpecMatrix>, expanded = draft.expanded) {
    onChange({ ...draft, matrix: { ...matrix, ...change }, expanded })
  }
  function check(key: string, label: string) {
    const group = groups.get(key)
    if (product && group)
      return (
        <span>
          {label}{' '}
          <span className="muted small-text">{count(group.length, columnLabel.behavior)}</span>
        </span>
      )
    const active = draft.expanded?.has(key)
    if (!group)
      return (
        <span>
          {label}{' '}
          <span className="muted small-text">
            {key.startsWith('action:') ? 'operation · no expected behaviors' : columnLabel.behavior}
          </span>
        </span>
      )
    return (
      <div className="matrix-action-label">
        {label}
        <Button
          small
          variant="quiet"
          aria-label={
            active ? 'Keep ' + label + ' grouped' : 'Expand ' + label + ' into expected behaviors'
          }
          onClick={() => {
            const expanded = new Map(draft.expanded)
            if (active) expanded.delete(key)
            else expanded.set(key, group)
            onChange({ ...draft, expanded })
          }}
        >
          {active ? 'Keep grouped' : 'Expand ' + count(group.length, columnLabel.behavior)}
        </Button>
      </div>
    )
  }
  const axis = (key: string) => {
    const dimension = dimensions.get(key)!
    return (
      <Values
        dimension={dimension}
        picked={picked}
        subset={Object.hasOwn(matrix.values, key) ? matrix.values[key] : undefined}
        set={(subset) => {
          const values = { ...matrix.values }
          if (subset) values[key] = subset
          else delete values[key]
          const update = regenerate ?? onChange
          update({ ...draft, matrix: { ...matrix, values } })
        }}
      />
    )
  }
  function list(section: 'dimensions' | 'columns', kinds: ColumnKind[]) {
    const isAxis = section === 'dimensions'
    const ordered = matrix[section]
    const visible = isAxis ? ordered : page.visible
    function change(index: number, offset: -1 | 0 | 1) {
      const copy = [...ordered]
      const [key] = copy.splice(index, 1)
      if (offset) copy.splice(index + offset, 0, key)
      const values = { ...matrix.values }
      if (!offset && isAxis) delete values[key]
      const expanded = new Map(draft.expanded)
      if (!offset && !isAxis) expanded.delete(key)
      patch({ [section]: copy, values }, expanded)
    }
    return (
      <section>
        <h3>{isAxis ? 'Parameters' : 'Operations & expected behaviors'}</h3>
        {isAxis && visible.length > 0 && regenerate && (
          <p className="matrix-row-count small-text" role="status">
            <strong>{rowCount === undefined ? 'Check selection' : count(rowCount, 'row')}</strong>
            {' · '}
            {product
              ? 'Values update every combination.'
              : 'Changing values rebuilds the rows and keeps matching ticks.'}
          </p>
        )}
        {!visible.length && (
          <span className="muted small-text">
            {isAxis
              ? 'Choose what varies between rows.'
              : 'Choose what to test for each configuration.'}
          </span>
        )}
        <div className={isAxis ? undefined : 'matrix-action-columns'}>
          {visible.map((key, i) => {
            const index = i + (isAxis ? 0 : page.start)
            const label = (isAxis ? dimensions.get(key)?.name : names.get(key)) || key
            const constrained =
              isAxis && matrix.profiles?.some((profile) => Object.hasOwn(profile.when, key))
            return (
              <div key={key} className="matrix-column-line">
                {isAxis ? axis(key) : check(key, label)}
                <IconButton
                  small
                  label={'Move ' + label + ' up'}
                  icon={ChevronUp}
                  disabled={!index}
                  onClick={() => change(index, -1)}
                />
                <IconButton
                  small
                  label={'Move ' + label + ' down'}
                  icon={ChevronDown}
                  disabled={index === ordered.length - 1}
                  onClick={() => change(index, 1)}
                />
                <IconButton
                  small
                  label={'Remove ' + label}
                  disabled={constrained}
                  title={
                    constrained
                      ? 'Remove this parameter from the supported profiles first'
                      : 'Remove ' + label
                  }
                  icon={X}
                  onClick={() => change(index, 0)}
                />
              </div>
            )
          })}
        </div>
        {!isAxis && page.controls}
        {adding && kinds.includes(adding) ? (
          <ColumnPicker
            key={adding}
            kind={adding}
            draft={draft}
            cancel={() => setAdding()}
            onAdd={(next) => {
              onChange(next)
              setAdding()
            }}
          />
        ) : (
          <div className="toolbar">
            {kinds.map((kind) => (
              <Button
                small
                key={kind}
                icon={Plus}
                disabled={!!adding}
                onClick={() => setAdding(kind)}
              >
                Add {columnLabel[kind]}
              </Button>
            ))}
          </div>
        )}
      </section>
    )
  }
  return (
    <div className="matrix-form-pair matrix-column-list">
      {list('dimensions', ['dimension'])}
      {list('columns', ['action', 'behavior'])}
    </div>
  )
}
