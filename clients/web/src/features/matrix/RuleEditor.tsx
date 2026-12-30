import type { Behavior, Definition, Matcher } from '../../generated'
import { Field, Notice, humanize } from '../../ui'
import { Editor, Filters, type EditActions, type EditRequest } from './Editor'
import { requiresCheck } from './declarations'

const fields: Record<Matcher['field'], string> = {
  exit_code: 'Exit code',
  stdout: 'Standard output',
  stderr: 'Standard error',
  http_status: 'HTTP status',
  body: 'Response body',
  json: 'JSON value',
  duration_ms: 'Duration (ms)',
  status: 'Observation status',
  grade: 'Agent grade',
}
const comparisons: Record<Matcher['comparison'], string> = {
  equals: 'Equals',
  not_equals: 'Does not equal',
  contains: 'Contains',
  not_contains: 'Does not contain',
  matches: 'Matches pattern',
  less_or_equal: 'At most',
  greater_or_equal: 'At least',
  exists: 'Exists',
}

export function expected(behavior: Behavior) {
  if (!requiresCheck(behavior)) return humanize(behavior.expectation)
  const { field, comparison, value, judge, pointer } = behavior.check
  if (field === 'grade') return 'Agent grade · ' + judge
  return [
    fields[field],
    field === 'json' && pointer,
    comparisons[comparison].toLowerCase(),
    comparison !== 'exists' && JSON.stringify(value),
  ]
    .filter(Boolean)
    .join(' ')
}

function CheckFields({
  value,
  definition,
  onChange,
}: {
  value: Matcher
  definition: Definition
  onChange: (check: Matcher) => void
}) {
  const judges = definition.agents.filter((agent) => agent.role === 'judge')
  function setField(field: Matcher['field']) {
    if (field === value.field) return
    const examples: Partial<Record<Matcher['field'], string>> = {
      exit_code: '0',
      http_status: '200',
      status: 'completed',
    }
    onChange({
      field,
      comparison: 'equals',
      value: examples[field] ?? '',
      pointer: '',
      judge: '',
      rubric: '',
    })
  }
  return (
    <>
      <div className="inventory-fields">
        <Field label="Observe">
          <select
            value={value.field}
            onChange={(e) => setField(e.target.value as Matcher['field'])}
          >
            {Object.entries(fields).map(([key, label]) => (
              <option key={key} value={key}>
                {label}
              </option>
            ))}
          </select>
        </Field>
        {value.field === 'grade' ? (
          <Field
            label="Judge"
            hint={!judges.length ? 'Create a judge in Agents first.' : undefined}
          >
            <select
              required
              value={value.judge}
              onChange={(e) => onChange({ ...value, judge: e.target.value })}
            >
              <option value="">Select a judge</option>
              {judges.map((agent) => (
                <option key={agent.key} value={agent.key}>
                  {agent.name}
                  {agent.disabled && ' (disabled)'}
                </option>
              ))}
            </select>
          </Field>
        ) : (
          <Field label="Comparison">
            <select
              value={value.comparison}
              onChange={(e) =>
                onChange({ ...value, comparison: e.target.value as Matcher['comparison'] })
              }
            >
              {Object.entries(comparisons).map(([key, label]) => (
                <option key={key} value={key}>
                  {label}
                </option>
              ))}
            </select>
          </Field>
        )}
      </div>
      {value.field === 'status' && (
        <Notice tone="warning">
          Completed observations can include failed browser assertions or HTTP errors. Check exit
          code 0 for browser success or the expected HTTP status for a request.
        </Notice>
      )}
      {value.field === 'json' && (
        <Field label="JSON pointer" hint="Leave empty for the whole value.">
          <input
            className="mono"
            value={value.pointer}
            placeholder="/items/0/name"
            onChange={(e) => onChange({ ...value, pointer: e.target.value })}
          />
        </Field>
      )}
      {value.field === 'grade' ? (
        <Field
          label="Rubric"
          hint="Describe the decision a deterministic assertion cannot make, including grounds for abstention."
        >
          <textarea
            required
            rows={3}
            value={value.rubric}
            onChange={(e) => onChange({ ...value, rubric: e.target.value })}
          />
        </Field>
      ) : (
        value.comparison !== 'exists' && (
          <Field label={value.comparison === 'matches' ? 'Regular expression' : 'Expected value'}>
            <textarea
              rows={2}
              className="mono"
              spellCheck={false}
              value={value.value}
              onChange={(e) => onChange({ ...value, value: e.target.value })}
            />
          </Field>
        )
      )}
    </>
  )
}

export type RuleEdit = Exclude<EditRequest, { section: 'cases' }>

export function RuleEditor({ request, ...actions }: EditActions & { request: RuleEdit }) {
  switch (request.section) {
    case 'actions':
      return (
        <Editor {...actions} {...request}>
          {(draft, patch) => (
            <Field label="Precondition" hint="What must be true before this operation starts?">
              <textarea
                rows={2}
                value={draft.precondition}
                onChange={(e) => patch({ precondition: e.target.value })}
              />
            </Field>
          )}
        </Editor>
      )
    case 'dimensions':
      return (
        <Editor {...actions} {...request}>
          {(draft, patch) => (
            <Field label="Values" hint="Enter one distinct value per line.">
              <textarea
                rows={5}
                className="mono"
                required
                value={draft.values.join('\n')}
                onChange={(e) => patch({ values: e.target.value.split('\n') })}
                onBlur={() => patch({ values: draft.values.filter((value) => value.trim()) })}
              />
            </Field>
          )}
        </Editor>
      )
    case 'exclusions':
      return (
        <Editor {...actions} {...request}>
          {(draft, patch, definition) => (
            <>
              <Field label="Reason">
                <textarea
                  rows={2}
                  value={draft.reason}
                  required
                  onChange={(e) => patch({ reason: e.target.value })}
                />
              </Field>
              <label className="inventory-check">
                <input
                  type="checkbox"
                  checked={draft.invalid}
                  onChange={(e) => patch({ invalid: e.target.checked })}
                />
                Mark these combinations as invalid
              </label>
              <Filters
                definition={definition}
                value={draft.when}
                onChange={(when) => patch({ when })}
              />
              {!Object.keys(draft.when).length && (
                <Notice tone="warning">
                  This rule affects every configuration. Choose parameter values to narrow it.
                </Notice>
              )}
            </>
          )}
        </Editor>
      )
    case 'behaviors':
      return (
        <Editor {...actions} {...request}>
          {(draft, patch, definition) => (
            <>
              <div className="inventory-fields">
                <Field label="Operation">
                  <select
                    value={draft.action}
                    required
                    onChange={(e) => patch({ action: e.target.value })}
                  >
                    <option value="">Select an operation</option>
                    {definition.actions.map((item) => (
                      <option value={item.key} key={item.key}>
                        {item.name}
                      </option>
                    ))}
                  </select>
                </Field>
                <Field label="Expectation">
                  <select
                    value={draft.expectation}
                    onChange={(e) =>
                      patch({ expectation: e.target.value as Behavior['expectation'] })
                    }
                  >
                    <option value="allow">Allow</option>
                    <option value="refuse">Refuse</option>
                    <option value="not_applicable">Not applicable</option>
                    <option value="unspecified">Unspecified</option>
                  </select>
                </Field>
              </div>
              {draft.expectation === 'refuse' && (
                <Notice>A refusal passes when the observed result matches the assertion.</Notice>
              )}
              {requiresCheck(draft) && (
                <CheckFields
                  definition={definition}
                  value={draft.check}
                  onChange={(check) => patch({ check })}
                />
              )}
              <label className="inventory-check">
                <input
                  type="checkbox"
                  checked={draft.critical}
                  onChange={(e) => patch({ critical: e.target.checked })}
                />
                Critical expected behavior
              </label>
              {draft.critical && (
                <span className="muted small-text">
                  Every trial must satisfy this expected behavior, even if the case permits fewer
                  passes.
                </span>
              )}
              <Filters
                definition={definition}
                value={draft.when}
                onChange={(when) => patch({ when })}
              />
            </>
          )}
        </Editor>
      )
  }
}
