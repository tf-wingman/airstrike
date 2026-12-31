import { useId } from 'react'
import { ArrowDown, ArrowUp, Plus, X } from 'lucide-react'
import type { Field } from './draft'
import './fields.css'

interface TextProps {
  label: string
  value?: string
  set: (value: string) => void
  required?: boolean
  multiline?: boolean
  hint?: string
  readOnly?: boolean
  choices?: string[]
  part?: string
}

export function Text({ label, value = '', set, required, multiline, hint, readOnly, choices, part }: TextProps) {
  const id = useId()
  const props = { value, required, name: label, readOnly, 'aria-label': label, 'data-part': part }
  return <label className="field">
    <span>{label}{required && ' *'}</span>
    {multiline
      ? <textarea {...props} onChange={e => set(e.target.value)} rows={2}/>
      : <input {...props} list={choices?.length ? id : undefined} onChange={e => set(e.target.value)}/>}
    {choices && <datalist id={id}>{[...new Set(choices.filter(Boolean))].map(c => <option key={c} value={c}/>)}</datalist>}
    {hint && <span className="muted">{hint}</span>}
  </label>
}

export function Lines({ label, values, set }: { label: string, values?: string[], set: (values: string[]) => void }) {
  return <Text label={label} multiline value={values?.join('\n')} set={value => set(value ? value.split('\n') : [])}
    hint="One item per line."/>
}

export function Fields({ title, entries, set, names, valueLabel = 'JSON value', nameLabel = 'Name' }: {
  title: string, entries: Field[], set: (entries: Field[]) => void, names?: string[], nameLabel?: string, valueLabel?: string
}) {
  return <fieldset className="suite-pairs">
    <legend>{title}</legend>
    {entries.map((field, index) => <div className="suite-pair" key={index}
      data-input={title === 'Inputs' ? field.name : undefined} data-check={nameLabel === 'Check ID' ? field.name : undefined}>
      <Text label={nameLabel} required value={field.name} choices={names}
        set={name => set(entries.with(index, { ...field, name }))}/>
      <Text label={valueLabel} required value={field.text} set={text => set(entries.with(index, { ...field, text }))}/>
      <button type="button" className="icon-button" aria-label={'Remove ' + title + ' item ' + (index + 1)}
        onClick={() => set(entries.filter((_, i) => i !== index))}><X/></button>
    </div>)}
    <button type="button" className="small" onClick={() => set([...entries, { name: '', text: '' }])}>
      <Plus/>Add to {title.toLowerCase()}
    </button>
  </fieldset>
}

export function RowControls<T>({ label, index, rows, set, ordered }: {
  label: string, index: number, rows: T[], set: (items: T[]) => void, ordered?: boolean
}) {
  function move(next: number) {
    set(rows.with(index, rows[next]).with(next, rows[index]))
  }
  return <div className="actions">
    {ordered && <>
      <button className="icon-button small" type="button" aria-label={'Move ' + label + ' up'}
        disabled={index === 0} onClick={() => move(index - 1)}><ArrowUp/></button>
      <button className="icon-button small" type="button" aria-label={'Move ' + label + ' down'}
        disabled={index === rows.length - 1} onClick={() => move(index + 1)}><ArrowDown/></button>
    </>}
    <button className="small ghost" type="button" aria-label={'Remove ' + label}
      onClick={() => set(rows.filter((_, i) => i !== index))}><X/>Remove</button>
  </div>
}
