import type { AgentRole, ChatAction, ChatView, TargetDetail } from '../../generated'
import { rowKey } from '../matrix/sheet'
import { productLookup } from '../matrix/product'
import { controlRequest } from './controlRequest'

export type ControlPreview =
  | { problem: string; action?: never; label?: never; effect?: never }
  | { problem?: never; action: ChatAction; label: string; effect: string }

// Only an explicit, current selection can change a setting. A matching
// sentence without one must never fall through to a broader Agent edit.
export function controlPreview(
  draft: string,
  selected: ChatView | undefined,
  { target, definition }: TargetDetail,
  role: AgentRole,
  owner: boolean,
): ControlPreview | undefined {
  const action = controlRequest(draft)
  if (!action) return
  if (role !== 'coordinator') return { problem: 'Choose the Coordinator to change a setting.' }
  if (!selected || !controlRequest(draft, selected.kind))
    return { problem: 'Select the matching control for chat first.' }
  if (selected.run_id || selected.job_id)
    return { problem: 'This is historical evidence. Select a working control.' }
  if (selected.dirty) return { problem: 'Save or discard your matrix edits first.' }
  const stale = { problem: 'The selection changed. Select the control again.' }
  if (selected.target_id !== target.id || selected.revision !== target.revision) return stale
  const { kind, key, enabled, column, config } = selected
  if (!owner && kind !== 'case' && kind !== 'agent')
    return { problem: 'Only Target owners can change this setting.' }
  const approved = { problem: 'Edit approved entries directly in the Target.' }
  const turnOn = (checked: boolean) => action === 'enable' || (action === 'toggle' && !checked)
  if (kind === 'cell' || kind === 'row') {
    const matrix = definition.matrices?.find((m) => m.key === key)
    if (!matrix) return stale
    if (matrix.origin === 'approved') return approved
    const id = rowKey(matrix.dimensions, config)
    const row = id && matrix.variants.find((v) => rowKey(matrix.dimensions, v.config) === id)
    const virtual = productLookup(definition, matrix)?.row(config)
    const intent = (key: string) =>
      virtual ? virtual.intent(key) : row ? row.cells[key] : undefined
    if (
      (!row && !virtual) ||
      (column && !matrix.columns.includes(column)) ||
      (kind === 'cell' && (!column || intent(column) !== selected.from)) ||
      (kind === 'row' && column)
    )
      return stale
    const columns = column ? [column] : matrix.columns
    const cells = columns.map(intent).filter((state) => state !== 'not_applicable')
    if (!cells.length) return { problem: 'This selection has no applicable cells.' }
    const on = turnOn(cells.every((state) => state === 'required'))
    const changed = cells.filter((state) => state !== (on ? 'required' : 'off')).length
    if (!changed) return { problem: on ? 'Already ticked.' : 'Already unticked.' }
    const skip = columns.length - cells.length
    const label = on ? 'Tick' : 'Untick'
    const effect =
      label +
      ' ' +
      changed +
      (changed === 1 ? ' cell' : ' cells') +
      (skip ? ', skip ' + skip + ' N/A' : '') +
      '. No run starts.'
    return {
      action,
      label,
      effect: effect + (matrix.origin === 'inferred' ? ' Marks the matrix manual.' : ''),
    }
  }

  const record = {
    host: definition.hosts,
    resource: definition.resources,
    campaign: definition.campaigns,
    case: definition.cases,
    agent: definition.agents,
    program: definition.programs,
  }[kind]?.find((entry) => entry.key === key)
  if (!record || enabled === undefined) return stale
  if ('origin' in record && record.origin === 'approved') return approved
  if ('role' in record && record.role === 'coordinator')
    return { problem: 'Manage Coordinators directly in Agents.' }
  if ('active' in record && (record.kind === 'recovery' || !record.parent))
    return { problem: 'Select a non-recovery Target Program clone.' }
  const current =
    'disabled' in record ? !record.disabled : 'retired' in record ? !record.retired : record.active
  if (current !== enabled) return stale
  const on = turnOn(current)
  if (on === current) return { problem: on ? 'Already on.' : 'Already off.' }
  const verbs = {
    agent: ['Suspend', 'Enable'],
    program: ['Deactivate', 'Activate'],
    campaign: ['Retire', 'Activate'],
  }
  const label = (verbs[kind as keyof typeof verbs] ?? ['Disable', 'Enable'])[Number(on)]
  const manual = 'origin' in record && record.origin === 'inferred'
  return {
    action,
    label,
    effect: label + ' this ' + kind + '.' + (manual ? ' Marks it manual.' : ''),
  }
}
