import type { Asset, CaseRecord, Check, Procedure, ProcedureStep, Step, Suite, Value, Values, Variant } from './records'

export interface Field { name: string, text: string }
export type DraftCheck = Omit<Check, 'expected'> & { expected: string }
export type DraftStep = Omit<Step, 'checks'> & { checks: DraftCheck[] }
export type DraftVariant = Omit<Variant, 'inputs' | 'expected'> & { inputs: Field[], expected: Field[] }
export type DraftCase = Omit<CaseRecord, 'parameters' | 'fixtures' | 'rules' | 'steps' | 'variants'> & {
  parameters: Field[]
  fixtures: Field[]
  rules: Field[]
  steps: DraftStep[]
  variants: DraftVariant[]
}
export type DraftLink = Omit<ProcedureStep, 'bindings'> & { bindings: Field[] }
export type DraftProcedure = Omit<Procedure, 'steps'> & { steps: DraftLink[] }
export type Draft = DraftCase | Suite | DraftProcedure
export type Kind = 'cases' | 'suites' | 'procedures'

export function create(kind: Kind, suite = ''): Asset {
  const header = { schema_version: 1, revision: 1, id: '', title: '', setup: '' }
  switch (kind) {
    case 'suites': return { ...header, purpose: '', boundary: '', case_ids: [] }
    case 'procedures': return { ...header, interface: '', outcome: '', cleanup: '', steps: [] }
    case 'cases': return { ...header, suite_id: suite, variants: [{ id: 'default' }], steps: [] }
  }
}

export function kindOf(record: Asset | Draft): Kind {
  if ('suite_id' in record) return 'cases'
  if ('case_ids' in record) return 'suites'
  return 'procedures'
}

function fields(values?: Values, json = false): Field[] {
  return Object.entries(values ?? {}).map(([name, value]) => ({ name, text: json ? JSON.stringify(value) : String(value) }))
}

// Retain intermediate edits such as an unfinished JSON string or unnamed input
// in the form. Convert once on preview or submit. The backend owns validation.
export function edit(record: Asset): Draft {
  if ('case_ids' in record) return record
  if ('interface' in record) return {
    ...record,
    steps: record.steps.map(step => ({ ...step, bindings: fields(step.bindings) }))
  }
  return {
    ...record,
    parameters: fields(record.parameters, true), fixtures: fields(record.fixtures), rules: fields(record.rules),
    steps: (record.steps ?? []).map(step => ({
      ...step,
      checks: (step.checks ?? []).map(check => ({
        ...check, expected: check.expected === undefined ? '' : JSON.stringify(check.expected)
      }))
    })),
    variants: (record.variants ?? []).map(variant => ({
      ...variant, inputs: fields(variant.inputs, true), expected: fields(variant.expected, true)
    }))
  }
}

function parse(text: string, label: string): Value {
  try {
    return JSON.parse(text, (_, value) => {
      if (typeof value === 'number' && (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))) {
        throw new RangeError('Number out of range')
      }
      return value
    })
  } catch (error) {
    if (error instanceof RangeError) throw new Error(label + ' has a number outside the safe range of this editor.')
    throw new Error(label + ' needs a JSON value. Use double quotes around text.')
  }
}

function entries<T>(items: Field[], label: string, convert: (text: string, name: string) => T) {
  const names = new Set<string>()
  return Object.fromEntries(items.map(({ name, text }) => {
    if (!name.trim()) throw new Error(label + ' needs a name for each value.')
    if (names.has(name)) throw new Error(label + ' has a duplicate name “' + name + '”.')
    names.add(name)
    return [name, convert(text, label + ' · ' + name)]
  }))
}

const plain = (text: string) => text

export function serialize(draft: Draft): Asset {
  if ('case_ids' in draft) return draft
  if ('interface' in draft) return {
    ...draft,
    steps: draft.steps.map((step, index) => ({
      ...step, bindings: entries(step.bindings, 'Bindings for step ' + (index + 1), plain)
    }))
  }
  return {
    ...draft,
    parameters: entries(draft.parameters, 'Parameters', parse),
    fixtures: entries(draft.fixtures, 'Fixtures', plain),
    rules: entries(draft.rules, 'Rules', plain),
    steps: draft.steps.map(step => ({
      ...step,
      checks: step.checks.map(({ expected, ...check }) =>
        expected.trim() ? { ...check, expected: parse(expected, 'Check ' + check.id) } : check)
    })),
    variants: draft.variants.map(variant => ({
      ...variant, inputs: entries(variant.inputs, 'Inputs for ' + variant.id, parse),
      expected: entries(variant.expected, 'Expectations for ' + variant.id, parse)
    }))
  }
}
