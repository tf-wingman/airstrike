import { useRef, useState } from 'react'
import { ArrowDown, ArrowUp, Plus, Trash2 } from 'lucide-react'
import type { Definition, Step, TestCase } from '../../generated'
import { Button, Dialog, Field, IconButton, Notice } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Selection } from '../resources/editor'
import { Attributes } from '../resources/inventory-editors'
import { Editor, Filters, type EditActions } from './Editor'
import { keyPattern, newStep, requiresCheck } from './declarations'
import { expected } from './RuleEditor'
import { CommandField } from './CommandRoutes'
import { TaskFields, taskNames } from './TaskFields'
import './case-editor.css'

function Steps({
  definition,
  steps,
  update,
}: {
  definition: Definition
  steps: Step[]
  update: (steps: Step[]) => void
}) {
  const [position, setPosition] = useState(0)
  const fields = useRef<HTMLDivElement>(null)
  const step = steps[position]
  const earlier = steps.slice(0, position)
  const outputs = earlier.filter((item) => ['http', 'agent'].includes(item.task.kind))
  const before = steps[position - 1]
  const after = steps[position + 1]
  const links = steps.filter((other) => other.requires.includes(step?.key))
  const duplicate = steps.some((item, index) => index !== position && item.key === step?.key)
  const up = !before
    ? 'Already first'
    : step.requires.includes(before.key)
      ? 'This step needs the previous step'
      : ''
  const down = !after
    ? 'Already last'
    : after.requires.includes(step.key)
      ? 'The next step requires this one'
      : ''
  const linked = links.length ? 'Required by ' + links.map((link) => link.key).join(', ') : ''
  const options = definition.behaviors.filter(
    (b) => b.action === step?.action && (requiresCheck(b) || step?.behaviors.includes(b.key)),
  )
  const parsers = definition.programs.filter((item) => item.kind === 'parser' && item.active)
  function patch(change: Partial<Step>) {
    update(steps.with(position, { ...step, ...change }))
  }
  function valid() {
    const input = fields.current?.querySelector<HTMLInputElement>(
      'input:invalid, select:invalid, textarea:invalid',
    )
    if (input) input.reportValidity()
    return !input
  }
  function add() {
    if (!valid()) return
    const next = newStep(steps)
    if (definition.actions.length === 1) next.action = definition.actions[0].key
    update([...steps, next])
    setPosition(steps.length)
  }
  function move(direction: number) {
    const next = position + direction
    update(steps.with(position, steps[next]).with(next, step))
    setPosition(next)
  }
  function remove() {
    update(steps.toSpliced(position, 1))
    setPosition(Math.max(0, position - 1))
  }
  return (
    <div className="stack case-steps">
      <div className="toolbar">
        <h3>Steps</h3>
        {step && (
          <>
            <select
              aria-label="Editing step"
              value={position}
              onChange={(e) => {
                if (valid()) setPosition(Number(e.target.value))
              }}
            >
              {steps.map((item, i) => (
                <option key={i} value={i}>
                  {i + 1}. {item.name || item.key} · {taskNames[item.task.kind]}
                </option>
              ))}
            </select>
            <IconButton
              icon={ArrowUp}
              label="Move step earlier"
              title={up || 'Move step earlier'}
              disabled={!!up}
              onClick={() => move(-1)}
            />
            <IconButton
              icon={ArrowDown}
              label="Move step later"
              title={down || 'Move step later'}
              disabled={!!down}
              onClick={() => move(1)}
            />
            <IconButton
              icon={Trash2}
              label="Remove step"
              title={linked || 'Remove step'}
              disabled={!!linked}
              onClick={remove}
            />
          </>
        )}
        <Button
          icon={Plus}
          onClick={add}
          disabled={steps.length >= 1024}
          title={steps.length >= 1024 ? 'Limit of 1,024 steps' : undefined}
        >
          Add step
        </Button>
      </div>
      {!step ? (
        <Notice tone="warning">An enabled test case needs at least one step.</Notice>
      ) : (
        <div className="stack" ref={fields} key={position}>
          <div className="inventory-fields">
            <Field label="Step name">
              <input value={step.name} onChange={(e) => patch({ name: e.target.value })} />
            </Field>
            <Field label="Step key" hint={linked || 'Unique within this test case'}>
              <input
                value={step.key}
                required
                pattern={keyPattern}
                maxLength={64}
                readOnly={!!linked && !duplicate}
                className="mono"
                ref={(element) => {
                  element?.setCustomValidity(duplicate ? 'Choose a unique step key.' : '')
                }}
                onChange={(e) => patch({ key: e.target.value })}
              />
            </Field>
          </div>
          <Field
            label="Operation"
            hint={
              step.behaviors.length
                ? 'Changing the operation clears the selected assertions.'
                : undefined
            }
          >
            <select
              required
              value={step.action}
              onChange={(e) => patch({ action: e.target.value, behaviors: [] })}
            >
              <option value="">Select an operation</option>
              {definition.actions.map((item) => (
                <option value={item.key} key={item.key}>
                  {item.name || item.key}
                </option>
              ))}
            </select>
          </Field>
          {step.action && (
            <Selection
              label="Assertions"
              items={options.map((b) => ({
                key: b.key,
                name: (b.name || b.key) + ' · ' + expected(b) + (b.critical ? ' · Critical' : ''),
              }))}
              selected={step.behaviors}
              onChange={(behaviors) => patch({ behaviors })}
              all="No assertions selected"
              empty="This operation has no expected behaviors to assert. Add one in the matrix."
            />
          )}
          {position > 0 && (
            <Selection
              label="Prerequisite steps"
              selected={step.requires}
              items={earlier.map((item) => ({ key: item.key, name: item.name || item.key }))}
              onChange={(requires) => patch({ requires })}
              all="None required"
              empty="No earlier steps"
            />
          )}
          {outputs.length > 0 && ['agent', 'browser', 'http'].includes(step.task.kind) && (
            <p className="muted small-text">
              Choose an HTTP or agent prerequisite to insert its output into a goal, a JSON value or
              a non-sensitive browser input in the same attempt.
            </p>
          )}
          <TaskFields
            task={step.task}
            dimensions={definition.dimensions}
            sources={outputs.filter((item) => step.requires.includes(item.key))}
            agents={definition.agents}
            onChange={(task) => patch({ task })}
          />
          <div className="inventory-fields">
            <Field label="Step timeout (ms)" hint="Use 0 for the default timeout.">
              <input
                type="number"
                min={0}
                max={86400000}
                required
                value={step.timeout_ms}
                onChange={(e) => patch({ timeout_ms: Number(e.target.value) })}
              />
            </Field>
            <Field label="Result parser">
              <select
                value={step.parser || 'result_parser'}
                onChange={(e) => patch({ parser: e.target.value })}
              >
                <option value="result_parser">Default parser</option>
                {parsers.map((item) => (
                  <option value={item.key} key={item.key}>
                    {item.name}
                  </option>
                ))}
              </select>
            </Field>
          </div>
        </div>
      )}
      {!steps.some((item) => item.behaviors.length > 0) && (
        <Notice tone="warning">
          No assertions are mapped. Select an expected behavior to collect evidence for the matrix.
        </Notice>
      )}
    </div>
  )
}

export function CaseEditor({
  value,
  creating,
  ...actions
}: EditActions & { value: TestCase; creating?: boolean }) {
  const { snapshot, navigate } = useWorkspace()
  const [hasActions] = useState(!!snapshot.definition.actions.length)
  if (!hasActions && creating) {
    return (
      <Dialog
        title="Add the first operation"
        onClose={actions.onClose}
        footer={
          <>
            <Button onClick={actions.onClose}>Cancel</Button>
            <Button variant="primary" onClick={() => navigate('matrix')}>
              Open Spec Matrices
            </Button>
          </>
        }
      >
        Each step exercises an operation. Define one in a Spec Matrix before adding a test case.
      </Dialog>
    )
  }
  return (
    <Editor section="cases" value={value} creating={creating} {...actions}>
      {(draft, patch, definition) => (
        <>
          <Steps definition={definition} steps={draft.steps} update={(steps) => patch({ steps })} />
          <details className="case-fields">
            <summary>Configuration and prerequisites</summary>
            <div className="stack">
              <p className="muted small-text">
                Unfiltered parameters include every value. Insert a parameter by key in supported
                task fields, for example{' '}
                <code>{'{{' + (definition.dimensions[0]?.key ?? 'parameter_key') + '}}'}</code>.
              </p>
              <Filters
                definition={definition}
                value={draft.when}
                onChange={(when) => patch({ when })}
              />
              <Selection
                label="Prerequisite cases"
                items={definition.cases.filter((item) => item.key !== draft.key)}
                selected={draft.requires}
                onChange={(requires) => patch({ requires })}
                all="None required"
                empty="No other cases"
              />
              <div className="inventory-fields">
                <CommandField
                  label="Build command"
                  value={draft.build}
                  onChange={(build) => patch({ build })}
                />
                <CommandField
                  label="Fixture command"
                  value={draft.fixture}
                  onChange={(fixture) => patch({ fixture })}
                />
              </div>
            </div>
          </details>
          <details className="case-fields">
            <summary>Hosts and resources</summary>
            <div className="stack">
              <Selection
                label="Test hosts"
                items={definition.hosts}
                selected={draft.hosts}
                onChange={(hosts) => patch({ hosts })}
                all="Any eligible host"
                empty="Runs wait for an eligible host"
              />
              <label className="inventory-check">
                <input
                  type="checkbox"
                  checked={draft.exclusive}
                  onChange={(e) => patch({ exclusive: e.target.checked })}
                />
                Require exclusive use of the host and claimed resources
              </label>
              <Attributes
                title="Required capabilities"
                values={draft.labels}
                onChange={(rows) => patch({ labels: Object.fromEntries(rows) })}
              />
              <Attributes
                title="Resource claims"
                numeric
                values={draft.claims}
                addLabel="Add claim"
                onChange={(rows) =>
                  patch({ claims: Object.fromEntries(rows.map(([k, v]) => [k, Number(v)])) })
                }
              />
              {!!definition.resources.length && (
                <span className="muted small-text">
                  Resource keys · {definition.resources.map((r) => r.key).join(', ')}
                </span>
              )}
            </div>
          </details>
          <div className="inventory-fields">
            <Field label="Trials" hint="Use 0 for one trial.">
              <input
                type="number"
                required
                min={0}
                max={1024}
                value={draft.trials}
                onChange={(e) => patch({ trials: Number(e.target.value) })}
              />
            </Field>
            <Field
              label="Minimum passes"
              hint="Use 0 for all trials. Critical expected behaviors must pass every trial."
            >
              <input
                type="number"
                required
                min={0}
                max={draft.trials || 1}
                value={draft.min_pass}
                onChange={(e) => patch({ min_pass: Number(e.target.value) })}
              />
            </Field>
          </div>
          <Field label="Tags" hint="One tag per line">
            <textarea
              rows={2}
              value={draft.tags.join('\n')}
              onChange={(e) => patch({ tags: e.target.value.split('\n') })}
              onBlur={() => patch({ tags: draft.tags.filter((tag) => tag.trim()) })}
            />
          </Field>
          <label className="inventory-check">
            <input
              type="checkbox"
              checked={draft.disabled}
              onChange={(e) => patch({ disabled: e.target.checked })}
            />
            Disable for future runs
          </label>
        </>
      )}
    </Editor>
  )
}
