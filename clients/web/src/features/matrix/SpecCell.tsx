import { Check, Info, Minus } from 'lucide-react'
import type { CellIntent, SpecMatrix } from '../../generated'
import { Status } from '../../ui'
import { move } from './Grid'
import { lights, tally, type Area, type SheetResult } from './sheet'
import './spec-cell.css'

export type SetArea = (area: Area, intent: CellIntent) => void

export function Box({ value }: { value?: CellIntent | 'mixed' }) {
  return (
    <span aria-hidden className={'spec-box spec-box-' + (value ?? 'unknown')}>
      {value === 'required' ? (
        <Check size={14} strokeWidth={3} />
      ) : value === 'mixed' ? (
        <Minus size={14} strokeWidth={3} />
      ) : value === 'not_applicable' ? (
        '—'
      ) : !value ? (
        '?'
      ) : null}
    </span>
  )
}

export function BulkTick({
  matrix,
  area,
  label,
  change,
  disabled,
}: {
  matrix: SpecMatrix
  area: Area
  label: string
  change: SetArea
  disabled: boolean
}) {
  const { checked, mixed, skipped, total, required } = tally(matrix, area)
  const detail =
    (checked ? 'Untick ' : 'Tick ') +
    (checked ? required : total - required) +
    ' · ' +
    skipped +
    ' skipped'
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={mixed ? 'mixed' : checked}
      aria-label={label}
      disabled={disabled || !total}
      title={label + ' · ' + detail}
      className="spec-bulk"
      onKeyDown={(e) => {
        if (e.altKey && e.key === 'Enter') e.preventDefault()
      }}
      onClick={(e) => {
        // A row captures the chat shortcut. A whole column or page cannot be attached.
        if (!e.altKey) change(area, checked ? 'off' : 'required')
      }}
    >
      <Box value={mixed ? 'mixed' : checked ? 'required' : 'off'} />
    </button>
  )
}

export function SpecCell({
  label,
  result,
  intent,
  frozen,
  changed,
  focusable,
  inspect,
  change,
  disabled,
  picking,
  selected,
  pick,
}: {
  label: string
  result?: SheetResult
  intent?: CellIntent
  frozen: boolean
  changed: boolean
  focusable: boolean
  inspect: () => void
  change: (intent: CellIntent) => void
  disabled: boolean
  picking?: boolean
  selected?: boolean
  pick?: () => void
}) {
  const light = result?.light
  const required = intent === 'required'
  const choice = required
    ? 'Required'
    : intent === 'off'
      ? 'Unticked'
      : intent === 'not_applicable'
        ? 'Not applicable'
        : 'Undecided'
  const editable = !picking && !frozen && !disabled && intent !== 'not_applicable'
  const description = [
    picking ? 'Select cell for chat' : '',
    label,
    frozen && required ? (light ? lights[light] : 'Outside this run') : choice,
    result?.detail,
    changed ? 'Unsaved change' : '',
    selected ? 'Selected for chat' : '',
  ]
    .filter(Boolean)
    .join(' · ')
  return (
    <td
      className="spec-cell"
      data-changed={changed || undefined}
      data-chat-selected={selected || undefined}
      onClickCapture={(event) => {
        if (!pick || (!picking && !event.altKey)) return
        event.preventDefault()
        event.stopPropagation()
        pick()
      }}
    >
      <button
        className="spec-primary"
        type="button"
        tabIndex={focusable ? 0 : -1}
        role={editable ? 'checkbox' : undefined}
        aria-checked={editable ? required : undefined}
        aria-label={description}
        aria-keyshortcuts={pick ? 'Alt+Enter' : undefined}
        title={description}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && e.altKey && pick) {
            e.preventDefault()
            pick()
            return
          }
          if (e.key === 'Enter' && editable) {
            e.preventDefault()
            inspect()
            return
          }
          move(e)
        }}
        onClick={() => (editable ? change(required ? 'off' : 'required') : inspect())}
      >
        {frozen ? (
          light ? (
            <>
              <Status status={light} compact label={description} />
              {light === 'fail' && result?.active && <Status status="running" compact />}
            </>
          ) : (
            <span className="spec-dash" aria-hidden>
              —
            </span>
          )
        ) : (
          <Box value={intent} />
        )}
        {!frozen && result?.gap && (
          <span className="spec-gap" aria-hidden>
            !
          </span>
        )}
      </button>
      {editable && (
        <button
          type="button"
          className="spec-info"
          tabIndex={-1}
          aria-label={'Inspect ' + label}
          title={'Inspect ' + label + ' (Enter)'}
          onClick={inspect}
        >
          <Info size={13} aria-hidden />
        </button>
      )}
    </td>
  )
}
