import { useId, useRef, useState } from 'react'
import { Pencil, Plus, Trash2 } from 'lucide-react'
import type { CommandRoute, Dimension } from '../../generated'
import { Button, Field, IconButton, Search } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Selection } from '../resources/editor'
import { withFilter } from '../resources/records'
import { count, usePage } from '../resources/shared'
import { keyPattern } from './declarations'
import { filterText } from './Rules'

export function CommandField({
  label,
  value,
  onChange,
  required,
}: {
  label: string
  value: string
  onChange: (value: string) => void
  required?: boolean
}) {
  const { bindings } = useWorkspace()
  const commands = new Set(
    bindings.filter((binding) => binding.enabled).flatMap((binding) => binding.commands),
  )
  const id = useId()
  return (
    <Field label={label} hint="Command key from a host binding">
      <input
        className="mono"
        required={required}
        list={id}
        value={value}
        pattern={keyPattern}
        maxLength={64}
        onChange={(e) => onChange(e.target.value)}
      />
      <datalist id={id}>
        {Array.from(commands, (key) => (
          <option key={key} value={key} />
        ))}
      </datalist>
    </Field>
  )
}

const limit = 1024
const pageSize = 6

function RouteEditor({
  route,
  dimensions,
  change,
  done,
  remove,
}: {
  route: CommandRoute
  dimensions: Dimension[]
  change: (route: CommandRoute) => void
  done: () => void
  remove?: () => void
}) {
  const fields = useRef<HTMLDivElement>(null)
  const { command, when } = route
  const [active, setActive] = useState(Object.keys(when)[0] ?? dimensions[0]?.key ?? '')
  const dimension = dimensions.find((item) => item.key === active)
  const hasCondition = Object.keys(when).length > 0
  const error = hasCondition ? '' : 'Select at least one parameter value for this route.'

  function finish() {
    const invalid = fields.current?.querySelector<HTMLInputElement>('input:invalid, select:invalid')
    if (invalid) invalid.reportValidity()
    else done()
  }

  return (
    <div className="stack" ref={fields}>
      <CommandField
        label="Command"
        required
        value={command}
        onChange={(command) => change({ ...route, command })}
      />
      <Field label="Route parameter" hint={hasCondition ? filterText(when) : error}>
        <select
          value={active}
          required
          ref={(element) => element?.setCustomValidity(error)}
          onChange={(e) => setActive(e.target.value)}
        >
          {dimensions.map(({ key, name }) => (
            <option key={key} value={key}>
              {name || key}
              {Object.hasOwn(when, key) && ' · ' + when[key].length + ' selected'}
            </option>
          ))}
        </select>
      </Field>
      {dimension && (
        <Selection
          key={active}
          label={dimension.name || active}
          items={dimension.values.map((key) => ({ key, name: key }))}
          selected={Object.hasOwn(when, active) ? when[active] : []}
          onChange={(values) => change({ ...route, when: withFilter(when, active, values) })}
          all="All values"
          empty="No values defined"
        />
      )}
      <div className="toolbar">
        <Button small onClick={finish}>
          Done editing route
        </Button>
        {remove && (
          <Button small variant="quiet" icon={Trash2} onClick={remove}>
            Remove route
          </Button>
        )}
      </div>
    </div>
  )
}

type EditRoutes = {
  dimensions: Dimension[]
  change: (routes: CommandRoute[]) => void
}

export function CommandRoutes({ routes, edit }: { routes: CommandRoute[]; edit?: EditRoutes }) {
  const [query, setQuery] = useState('')
  const [position, setPosition] = useState<number | undefined>(() =>
    edit && routes.length === 1 && !Object.keys(routes[0].when).length ? 0 : undefined,
  )
  const editing = edit && position !== undefined && routes[position]
  const terms = query.trim().toLowerCase().split(/\s+/)
  const matches = (editing ? [] : routes)
    .map(({ command, when }, index) => ({ index, command, condition: filterText(when) }))
    .filter(({ command, condition }) => {
      const text = (command + ' ' + condition).toLowerCase()
      return terms.every((term) => text.includes(term))
    })
  const page = usePage(matches, 'Routes', pageSize, query)
  return (
    <section className="stack command-routes" aria-label="Command routes">
      {edit && (
        <div className="toolbar">
          <strong>
            {editing
              ? 'Route ' + (position + 1) + ' of ' + routes.length
              : count(routes.length, 'route')}
          </strong>
          {!editing && (
            <Button
              small
              icon={Plus}
              disabled={routes.length >= limit}
              title={routes.length >= limit ? 'Limit of 1,024 routes' : undefined}
              onClick={() => {
                setQuery('')
                setPosition(routes.length)
                edit.change([...routes, { command: '', when: {} }])
              }}
            >
              Add route
            </Button>
          )}
        </div>
      )}
      <p className="small-text muted">
        Each selected configuration must match exactly one command route.
      </p>
      {edit && editing && position !== undefined ? (
        <RouteEditor
          route={editing}
          dimensions={edit.dimensions}
          change={(route) => edit.change(routes.with(position, route))}
          done={() => setPosition(undefined)}
          remove={
            routes.length > 1
              ? () => {
                  edit.change(routes.toSpliced(position, 1))
                  setPosition(undefined)
                }
              : undefined
          }
        />
      ) : (
        <>
          {(routes.length > pageSize || query) && (
            <div
              onKeyDown={(e) => {
                if (e.key === 'Enter' && e.target instanceof HTMLInputElement) e.preventDefault()
              }}
            >
              <Search
                label="Filter routes"
                placeholder="Filter commands or conditions…"
                value={query}
                onChange={setQuery}
              />
            </div>
          )}
          {!matches.length && <p className="muted">No matching routes</p>}
          {page.visible.map(({ index, command, condition }) => (
            <div key={index} className="inventory-line">
              <div>
                <code>{command}</code>
                <div className="small-text muted">{condition}</div>
              </div>
              {edit && (
                <IconButton
                  icon={Pencil}
                  label={'Edit route ' + (index + 1)}
                  small
                  onClick={() => setPosition(index)}
                />
              )}
            </div>
          ))}
          {page.controls}
        </>
      )}
    </section>
  )
}
