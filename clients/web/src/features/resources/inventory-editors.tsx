import { useState } from 'react'
import { Plus, X } from 'lucide-react'
import type { Host, Resource } from '../../generated'
import { Button, Field, IconButton, Notice } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Editor, Selection } from './editor'
import { newHost, newResource, profileConflict } from './records'

interface Props<T> {
  value?: T
  onClose: () => void
  onSaved: (entry: T) => void
}

type Row = [string, string]

export function Attributes({
  title,
  addLabel,
  values,
  numeric,
  minimum = 1,
  onChange,
}: {
  title: string
  addLabel?: string
  values: Host['labels'] | Host['capacity']
  numeric?: boolean
  minimum?: number
  onChange: (rows: Row[]) => void
}) {
  const [rows, setRows] = useState<Row[]>(() =>
    Object.entries(values).map(([key, value]) => [key, String(value)]),
  )

  function update(next: Row[]) {
    setRows(next)
    onChange(next)
  }

  function edit(i: number, row: Row) {
    update(rows.map((old, index) => (index === i ? row : old)))
  }

  return (
    <fieldset data-map="" className="inventory-map">
      <legend>{title}</legend>
      {rows.map(([key, value], i) => (
        <div key={i} className="row">
          <input
            className="mono"
            value={key}
            required
            aria-label={title + ' key ' + (i + 1)}
            placeholder={numeric ? 'Resource key' : 'Capability key'}
            ref={(el) => {
              const duplicate = rows.some(([k], index) => index !== i && k === key)
              el?.setCustomValidity(duplicate ? 'Each key must be unique.' : '')
            }}
            onChange={(e) => edit(i, [e.target.value, value])}
          />
          <input
            type={numeric ? 'number' : 'text'}
            aria-label={title + ' value ' + (i + 1)}
            placeholder={numeric ? 'Quantity' : 'Value'}
            value={value}
            required
            min={numeric ? minimum : undefined}
            onChange={(e) => edit(i, [key, e.target.value])}
          />
          <IconButton
            label={'Remove ' + title.toLowerCase() + ' row ' + (i + 1)}
            icon={X}
            onClick={() => update(rows.filter((_, index) => index !== i))}
          />
        </div>
      ))}
      <Button small icon={Plus} onClick={() => update([...rows, ['', numeric ? '1' : '']])}>
        {addLabel ?? (numeric ? 'Add capacity' : 'Add capability')}
      </Button>
    </fieldset>
  )
}

function Options({
  item,
  patch,
}: {
  item: Host | Resource
  patch: (change: { notes: string } | { disabled: boolean }) => void
}) {
  return (
    <>
      <Field label="Notes" hint="Keep credentials and secrets out of the inventory.">
        <textarea rows={2} value={item.notes} onChange={(e) => patch({ notes: e.target.value })} />
      </Field>
      <label className="inventory-check">
        <input
          type="checkbox"
          checked={item.disabled}
          onChange={(e) => patch({ disabled: e.target.checked })}
        />
        Disable for future runs
      </label>
    </>
  )
}

export function HostEditor({ value, onClose, onSaved }: Props<Host>) {
  const { bindings } = useWorkspace()
  return (
    <Editor initial={value ?? newHost()} creating={!value} onClose={onClose} onSaved={onSaved}>
      {(host, patch, base) => {
        const profile = bindings.find((binding) => binding.key === host.binding)
        const conflict = profileConflict(host, profile)
        const shadowed = base.resources.filter((r) => Object.hasOwn(host.capacity, r.key))
        const used = new Set(base.hosts.filter((h) => h.key !== value?.key).map((h) => h.binding))
        return (
          <>
            <div className="inventory-fields">
              <Field
                label="Execution profile"
                hint="Profiles set the connection and permissions on the server."
              >
                <select
                  value={host.binding}
                  onChange={(e) => {
                    const binding = bindings.find((b) => b.key === e.target.value)
                    patch(
                      binding
                        ? {
                            binding: binding.key,
                            transport: binding.transport,
                            platform: binding.platform,
                            architecture: binding.architecture,
                          }
                        : { binding: '' },
                    )
                  }}
                >
                  <option value="">Unbound</option>
                  {host.binding && !profile && (
                    <option value={host.binding} disabled>
                      {host.binding} · Unavailable
                    </option>
                  )}
                  {bindings.map((b) => (
                    <option key={b.key} value={b.key} disabled={!b.enabled || used.has(b.key)}>
                      {b.name && b.name !== b.key ? b.name + ' · ' : ''}
                      {b.key} · {b.transport === 'ssh' ? 'SSH' : 'Local'}
                      {used.has(b.key) ? ' · In use' : !b.enabled && ' · Disabled'}
                    </option>
                  ))}
                </select>
              </Field>
              <Field
                label="Connection"
                hint={
                  host.transport === 'local'
                    ? 'Local means the execution service machine.'
                    : 'The server handles SSH keys and credentials.'
                }
              >
                <select
                  value={host.transport}
                  disabled={!!host.binding}
                  onChange={(e) => patch({ transport: e.target.value === 'ssh' ? 'ssh' : 'local' })}
                >
                  <option value="local">Local</option>
                  <option value="ssh">SSH</option>
                </select>
              </Field>
            </div>
            {value?.binding && value.binding !== host.binding && (
              <Notice tone="warning">
                This change releases the original profile. Disabling the host without changing its
                profile retains its dedication.
              </Notice>
            )}
            {!profile?.enabled && (
              <Notice tone="warning">
                You can declare this host now. Probing and execution need an enabled profile
                dedicated to this target.
              </Notice>
            )}
            <div className="inventory-fields">
              <Field label="Platform">
                <input
                  value={host.platform}
                  placeholder="linux"
                  onChange={(e) => patch({ platform: e.target.value })}
                />
              </Field>
              <Field label="Architecture">
                <input
                  value={host.architecture}
                  placeholder="x86_64"
                  onChange={(e) => patch({ architecture: e.target.value })}
                />
              </Field>
              <fieldset>
                <legend>Roles</legend>
                <div className="toolbar">
                  <label className="inventory-check">
                    <input
                      type="checkbox"
                      checked={host.build}
                      onChange={(e) => patch({ build: e.target.checked })}
                    />
                    Build
                  </label>
                  <label className="inventory-check">
                    <input
                      type="checkbox"
                      checked={host.test}
                      onChange={(e) => patch({ test: e.target.checked })}
                    />
                    Test
                  </label>
                </div>
              </fieldset>
              <Field label="Parallel jobs" hint="Defaults to one">
                <input
                  type="number"
                  min={1}
                  placeholder="1"
                  value={host.parallelism || ''}
                  onChange={(e) => patch({ parallelism: Number(e.target.value) })}
                />
              </Field>
            </div>
            {conflict && <Notice tone="warning">{conflict}</Notice>}
            <Attributes
              title="Capabilities"
              values={host.labels}
              onChange={(rows) => patch({ labels: Object.fromEntries(rows) })}
            />
            <Attributes
              title="Capacity"
              values={host.capacity}
              numeric
              minimum={0}
              onChange={(rows) =>
                patch({ capacity: Object.fromEntries(rows.map(([k, v]) => [k, Number(v)])) })
              }
            />
            {!!shadowed.length && (
              <Notice tone="warning">
                Shared resources take precedence over local capacity for{' '}
                {shadowed.map((r) => r.key).join(', ')}.
              </Notice>
            )}
            <Options item={host} patch={patch} />
          </>
        )
      }}
    </Editor>
  )
}

export function ResourceEditor({
  value,
  host,
  onClose,
  onSaved,
}: Props<Resource> & { host?: string }) {
  return (
    <Editor
      initial={value ?? newResource(host)}
      creating={!value}
      onClose={onClose}
      onSaved={onSaved}
    >
      {(item, patch, base) => (
        <>
          {item.key && base.hosts.some((h) => Object.hasOwn(h.capacity, item.key)) && (
            <Notice tone="warning">
              This resource takes precedence over local capacity with the same key, even on
              unattached hosts.
            </Notice>
          )}
          <Field label="Kind">
            <input
              value={item.kind}
              placeholder="Disk, account, service…"
              onChange={(e) => patch({ kind: e.target.value })}
            />
          </Field>
          <div className="inventory-fields">
            <Field
              label="Total capacity"
              hint="Zero keeps the requirement visible until provisioned."
            >
              <input
                type="number"
                min={0}
                placeholder="0"
                value={item.capacity || ''}
                onChange={(e) => patch({ capacity: Number(e.target.value) })}
              />
            </Field>
            <Field label="Unit">
              <input
                value={item.unit}
                placeholder="GiB, slots, seats…"
                onChange={(e) => patch({ unit: e.target.value })}
              />
            </Field>
          </div>
          <Selection
            label="Attached hosts"
            items={base.hosts}
            selected={item.hosts}
            onChange={(hosts) => patch({ hosts })}
            all="All current and future hosts share this capacity."
            empty="This resource will be available to all hosts added to the target."
          />
          <Options item={item} patch={patch} />
        </>
      )}
    </Editor>
  )
}
