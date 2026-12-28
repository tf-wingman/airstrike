import { useId } from 'react'
import { Plus, X } from 'lucide-react'
import type { Agent, JsonValue, Task } from '../../generated'
import { Button, Field, IconButton, Notice } from '../../ui'
import { useWorkspace } from '../../workspace'
import { keyPattern, newTask } from './declarations'
import './task.css'

export const taskNames: Record<Task['kind'], string> = {
  command: 'Bound command',
  http: 'HTTP request',
  browser: 'Browser',
  script: 'Sandbox script',
  echo: 'Echo',
  agent: 'Agent driver',
}

const operations = {
  visible: 'Visible',
  hidden: 'Hidden',
  text: 'Text contains',
  url: 'URL contains',
  media: 'Media loaded',
  click: 'Click',
  fill: 'Fill',
  press: 'Press key',
  upload: 'Upload',
  goto: 'Navigate',
}
const locators = {
  css: 'CSS',
  role: 'Role',
  label: 'Label',
  text: 'Text',
  test_id: 'Test ID',
  placeholder: 'Placeholder',
}
type JsonRecord = Record<string, JsonValue>
function record(value: JsonValue): value is JsonRecord {
  return !!value && typeof value === 'object' && !Array.isArray(value)
}

function Operation({
  value,
  update,
  index,
}: {
  value: JsonValue
  update: (v: JsonRecord) => void
  index: number
}) {
  if (!record(value) || typeof value.op !== 'string' || !Object.hasOwn(operations, value.op))
    return (
      <Notice tone="warning">
        Operation {index} needs a supported type. Edit it in JSON or remove it.
      </Notice>
    )
  const op = value.op
  const selector = value.selector
  const locator = record(selector)
    ? Object.keys(locators).find((key) => Object.hasOwn(selector, key))
    : 'css'
  const argument =
    op === 'goto'
      ? 'url'
      : op === 'upload'
        ? 'file'
        : op === 'press'
          ? 'key'
          : ['fill', 'text', 'url'].includes(op)
            ? 'value'
            : ''
  const changeType = (next: string) => {
    const fresh: JsonRecord = { op: next }
    for (const key of ['id', 'timeout_ms']) if (value[key] !== undefined) fresh[key] = value[key]
    if (next !== 'goto' && next !== 'url' && selector) {
      fresh.selector = selector
      if (value.nth !== undefined) fresh.nth = value.nth
    }
    if (next === 'fill') fresh.value = ''
    update(fresh)
  }
  const changeSelector = (text: string) => {
    if (!locator) return
    if (!text && op === 'press' && locator === 'css') {
      const next = { ...value }
      delete next.selector
      delete next.nth
      update(next)
    } else {
      update({
        ...value,
        selector:
          locator === 'css' ? text : { ...(record(selector) ? selector : {}), [locator]: text },
      })
    }
  }
  return (
    <>
      <Field label={'Operation ' + index}>
        <select value={op} onChange={(e) => changeType(e.target.value)}>
          {Object.entries(operations).map(([id, label]) => (
            <option key={id} value={id}>
              {label}
            </option>
          ))}
        </select>
      </Field>
      {op !== 'goto' &&
        op !== 'url' &&
        (locator ? (
          <>
            <Field label="Locator">
              <select
                value={locator}
                onChange={(e) => {
                  if (op === 'press' && e.target.value === 'css') {
                    const next = { ...value }
                    delete next.selector
                    delete next.nth
                    update(next)
                  } else
                    update({
                      ...value,
                      selector: e.target.value === 'css' ? '' : { [e.target.value]: '' },
                    })
                }}
              >
                {Object.entries(locators).map(([key, label]) => (
                  <option value={key} key={key}>
                    {label}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Selector">
              <input
                required={op !== 'press' || locator !== 'css'}
                value={String((record(selector) ? selector[locator] : selector) ?? '')}
                maxLength={locator === 'role' ? 64 : 4096}
                onChange={(e) => changeSelector(e.target.value)}
              />
            </Field>
            {locator === 'role' && record(selector) && (
              <Field label="Accessible name">
                <input
                  value={String(selector.name ?? '')}
                  onChange={(e) =>
                    update({
                      ...value,
                      selector: e.target.value
                        ? { role: selector.role, name: e.target.value }
                        : { role: selector.role },
                    })
                  }
                />
              </Field>
            )}
          </>
        ) : (
          <Notice tone="warning">Review the selector in JSON.</Notice>
        ))}
      {argument && (
        <Field
          label={
            argument === 'file'
              ? 'Staged filename'
              : argument === 'key'
                ? 'Key to press'
                : argument === 'url'
                  ? 'Destination'
                  : 'Value'
          }
        >
          {argument === 'value' ? (
            <textarea
              rows={1}
              required={op !== 'fill'}
              value={String(value[argument] ?? '')}
              onChange={(e) => update({ ...value, [argument]: e.target.value })}
            />
          ) : (
            <input
              required
              value={String(value[argument] ?? '')}
              onChange={(e) => update({ ...value, [argument]: e.target.value })}
            />
          )}
        </Field>
      )}
    </>
  )
}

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

export function TaskFields({
  task,
  agents,
  onChange,
}: {
  task: Task
  agents: Agent[]
  onChange: (task: Task) => void
}) {
  const drivers = agents.filter((agent) => agent.role === 'test_driver')
  const method = task.kind === 'http' ? task.method.toUpperCase() || 'GET' : ''
  const writes = ['POST', 'PUT', 'PATCH', 'DELETE'].includes(method)
  return (
    <>
      <Field label="Task">
        <select
          value={task.kind}
          onChange={(e) => onChange(newTask(e.target.value as Task['kind']))}
        >
          {Object.entries(taskNames).map(([kind, label]) => (
            <option value={kind} key={kind}>
              {label}
            </option>
          ))}
        </select>
      </Field>
      {task.kind === 'command' && (
        <CommandField
          label="Command"
          value={task.command}
          required
          onChange={(command) => onChange({ ...task, command })}
        />
      )}
      {task.kind === 'script' && (
        <Field label="Script" hint="Requires a host binding with sandbox support.">
          <textarea
            rows={5}
            required
            className="mono"
            spellCheck={false}
            value={task.script}
            onChange={(e) => onChange({ ...task, script: e.target.value })}
          />
        </Field>
      )}
      {task.kind === 'echo' && (
        <div className="inventory-fields">
          <Field label="Output">
            <textarea
              rows={2}
              value={task.text}
              onChange={(e) => onChange({ ...task, text: e.target.value })}
            />
          </Field>
          <Field label="Delay (ms)">
            <input
              type="number"
              min={0}
              value={task.delay_ms}
              onChange={(e) => onChange({ ...task, delay_ms: Number(e.target.value) })}
            />
          </Field>
        </div>
      )}
      {(task.kind === 'http' || task.kind === 'browser') && (
        <Field label="URL" hint="Use a fixed origin allowed by the host.">
          <input
            type="url"
            maxLength={8192}
            required
            value={task.url}
            onChange={(e) => onChange({ ...task, url: e.target.value })}
          />
        </Field>
      )}
      {task.kind === 'http' && (
        <>
          <Field label="Method">
            <select value={method} onChange={(e) => onChange({ ...task, method: e.target.value })}>
              {['GET', 'HEAD', 'OPTIONS', 'POST', 'PUT', 'PATCH', 'DELETE'].map((item) => (
                <option key={item}>{item}</option>
              ))}
            </select>
          </Field>
          {(writes || !!task.body) && (
            <Field
              label="Request body"
              hint={!writes ? 'Clear the body or choose a write method.' : undefined}
            >
              <textarea
                rows={4}
                className="mono"
                value={task.body}
                onChange={(e) => onChange({ ...task, body: e.target.value })}
                ref={(element) => {
                  element?.setCustomValidity(
                    writes || !task.body ? '' : 'This method does not allow a request body.',
                  )
                }}
              />
            </Field>
          )}
        </>
      )}
      {task.kind === 'browser' && (
        <>
          {task.steps.map((value, index) => (
            <div key={index} className="matrix-operation">
              <Operation
                index={index + 1}
                value={value}
                update={(operation) =>
                  onChange({ ...task, steps: task.steps.with(index, operation) })
                }
              />
              <IconButton
                icon={X}
                label={'Remove operation ' + (index + 1)}
                onClick={() => onChange({ ...task, steps: task.steps.toSpliced(index, 1) })}
              />
            </div>
          ))}
          <div className="toolbar">
            <Button
              small
              icon={Plus}
              disabled={task.steps.length >= 256}
              title={task.steps.length >= 256 ? 'Limit of 256 browser operations' : undefined}
              onClick={() =>
                onChange({ ...task, steps: [...task.steps, { op: 'visible', selector: '' }] })
              }
            >
              Add browser operation
            </Button>
            <label className="inventory-check">
              <input
                type="checkbox"
                checked={task.screenshot}
                onChange={(e) => onChange({ ...task, screenshot: e.target.checked })}
              />
              Capture screenshot
            </label>
          </div>
          <p className="small-text muted">
            The browser opens the URL first. Check exit code 0 for success. Use JSON for operation
            IDs, match indexes and timeouts.
          </p>
        </>
      )}
      {task.kind === 'agent' && (
        <>
          <Field
            label="Test driver"
            hint={!drivers.length ? 'Create a Test Driver in Agents first.' : undefined}
          >
            <select
              required
              value={task.agent}
              onChange={(e) => onChange({ ...task, agent: e.target.value })}
            >
              <option value="">Select an agent</option>
              {drivers.map((driver) => (
                <option value={driver.key} key={driver.key}>
                  {driver.name}
                  {driver.disabled && ' (disabled)'}
                </option>
              ))}
            </select>
          </Field>
          <Field label="Goal">
            <textarea
              required
              rows={3}
              value={task.goal}
              onChange={(e) => onChange({ ...task, goal: e.target.value })}
            />
          </Field>
          <Field
            label="Why use an agent?"
            hint="Describe the impact and the evidence a scripted task would miss."
          >
            <textarea
              required
              rows={2}
              value={task.rationale}
              onChange={(e) => onChange({ ...task, rationale: e.target.value })}
            />
          </Field>
        </>
      )}
    </>
  )
}
