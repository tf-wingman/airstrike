import type { Definition, Program } from '../../generated'
import { Field, JsonEditor, Notice, humanize } from '../../ui'

type Fields = Record<string, unknown>
const formats = ['preserve', 'json', 'json_lines', 'key_value']
const sources = ['stdout', 'stderr']
const evidence = ['stdout', 'stderr', 'data', 'exit_code', 'http_status', 'files']
const accents = ['indigo', 'teal', 'slate', 'amber']

function settings(program: Program): Fields | null {
  try {
    const data = JSON.parse(program.content)
    return data && typeof data === 'object' && !Array.isArray(data) ? data : null
  } catch {
    return null
  }
}

function strings(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((item) => typeof item === 'string') : []
}

export function validateProgram(program: Program) {
  const data = settings(program)
  if (!data) return 'Program content must be a JSON object.'
  const fields = {
    collector: ['require', 'steps'],
    renderer: ['title', 'subtitle', 'accent'],
    recovery: ['max_retries', 'cases'],
    parser: ['format', 'source'],
  }[program.kind]
  const unknown = Object.keys(data).find((key) => !fields.includes(key))
  if (unknown !== undefined) return 'Unknown setting “' + unknown + '”.'
  for (const field of fields) {
    const value = data[field]
    if (value === undefined) continue
    if (['steps', 'require', 'cases'].includes(field)) {
      if (!Array.isArray(value) || strings(value).length !== value.length)
        return 'Use an array of strings for ' + field + '.'
    } else if (field === 'max_retries') {
      if (typeof value !== 'number' || ![0, 1, 2, 3].includes(value))
        return 'Choose zero to three retries.'
    } else if (typeof value !== 'string') return 'Use text for ' + field + '.'
  }
  if (program.kind === 'recovery' && data.max_retries && !strings(data.cases).length)
    return 'Select at least one case for retries.'
}

interface Props {
  program: Program
  base: Definition
  onChange: (content: string) => void
}

export function ProgramFields({ program, base, onChange }: Props) {
  const data = settings(program)
  const issue = validateProgram(program)
  const patch = (key: string, value: unknown) =>
    onChange(JSON.stringify({ ...data, [key]: value }, null, 2))
  const text = (key: string) => (typeof data?.[key] === 'string' ? data[key] : '')

  function options(label: string, key: string, choices: string[]) {
    const value = text(key)
    return (
      <Field label={label}>
        <select value={value} onChange={(event) => patch(key, event.target.value)}>
          {!value && <option value="">Use default</option>}
          {!!value && !choices.includes(value) && <option value={value}>{value} (unknown)</option>}
          {choices.map((choice) => (
            <option value={choice} key={choice}>
              {humanize(choice)}
            </option>
          ))}
        </select>
      </Field>
    )
  }

  function checks(label: string, key: string, choices: string[]) {
    const selected = strings(data?.[key])
    const all = [...new Set([...choices, ...selected])]
    return (
      <fieldset className="agents-fields agents-compact">
        <legend>{label}</legend>
        {all.length ? (
          <div className="agents-options">
            {all.map((item) => (
              <label className="row" key={item}>
                <input
                  type="checkbox"
                  checked={selected.includes(item)}
                  onChange={(e) =>
                    patch(
                      key,
                      e.target.checked ? [...selected, item] : selected.filter((v) => v !== item),
                    )
                  }
                />
                <span>
                  {item}
                  {!choices.includes(item) && ' (unknown)'}
                </span>
              </label>
            ))}
          </div>
        ) : (
          <span className="small-text muted">No matching entries in this Target.</span>
        )}
      </fieldset>
    )
  }

  return (
    <>
      {data && (
        <>
          {program.kind === 'parser' && (
            <div className="agents-columns">
              {options('Format', 'format', formats)}
              {options('Source', 'source', sources)}
            </div>
          )}
          {program.kind === 'collector' && (
            <>
              {checks('Require evidence', 'require', evidence)}
              {checks(
                'Limit to step keys · empty matches all',
                'steps',
                base.cases.flatMap((c) => c.steps.map((s) => s.key)),
              )}
            </>
          )}
          {program.kind === 'renderer' && (
            <>
              <div className="agents-columns">
                <Field label="Report title">
                  <input value={text('title')} onChange={(e) => patch('title', e.target.value)} />
                </Field>
                {options('Accent', 'accent', accents)}
              </div>
              <Field
                label="Subtitle"
                hint={
                  <span>
                    Use double braces for <code>{'{{run_id}}'}</code>, target_id, source_revision,
                    campaign, host, verdict or run_revision.
                  </span>
                }
              >
                <input
                  value={text('subtitle')}
                  onChange={(e) => patch('subtitle', e.target.value)}
                />
              </Field>
            </>
          )}
          {program.kind === 'recovery' && (
            <>
              <Field
                label="Maximum retries"
                hint="Only independently verified safe operations can be retried."
              >
                <select
                  value={typeof data.max_retries === 'number' ? data.max_retries : 0}
                  onChange={(e) => patch('max_retries', Number(e.target.value))}
                >
                  {[0, 1, 2, 3].map((n) => (
                    <option key={n}>{n}</option>
                  ))}
                </select>
              </Field>
              {checks(
                'Allowed case keys',
                'cases',
                base.cases.map((c) => c.key),
              )}
            </>
          )}
        </>
      )}
      {issue && <Notice tone="warning">{issue}</Notice>}
      <details>
        <summary>Program content JSON</summary>
        <JsonEditor
          label="Content JSON"
          value={program.content}
          rows={7}
          onChange={onChange}
          hint="The server validates all settings on save."
        />
      </details>
    </>
  )
}
