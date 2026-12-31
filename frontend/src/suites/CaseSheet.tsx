import { useEffect, useMemo, useRef } from 'react'
import { useResource } from '../api'
import { JsonLiteral } from '../theme/JsonLiteral'
import type { Navigate } from '../types'
import type { CaseRecord, Check, ResolvedCase, Step, Tree, Value, Variant } from './records'
import { Facts, FilePreview, methodName, ValuesList } from './Sheet'
import { VariantChooser } from './VariantChooser'
import { literal } from './variants'

export interface Selection {
  variant: string
  check_id?: string
  step_id?: string
  filters: Record<string, string>
}

interface Props {
  endpoint: string
  tree: Tree
  record: CaseRecord
  selected: Selection
  select: (selection: Selection) => void
  navigate: Navigate
}

const comparisons = new Map([
  ['eq', 'equals'], ['ne', 'differs from'], ['gt', 'is greater than'], ['ge', 'is at least'],
  ['lt', 'is less than'], ['le', 'is at most'], ['manual', 'manual comparison'], ['judgment', 'human judgment']
])

export function Expectation({ check }: { check: Check }) {
  return <><strong>{check.observed || 'Missing observation'}</strong> {comparisons.get(check.comparison) ?? (check.comparison || 'Missing comparison')}{' '}
    {check.expected === undefined ? <strong>Missing expectation</strong> : <JsonLiteral>{literal(check.expected)}</JsonLiteral>}
    {check.tolerance !== undefined && ' ± ' + check.tolerance}{check.unit && ' ' + check.unit}</>
}

export function Observation({ check, active, select }: { check: Check, active?: boolean, select?: () => void }) {
  return <div className={'suite-observation' + (active ? ' selected' : '')}>
    <div className="row">
      {select ? <button className="link mono" onClick={select} aria-pressed={active}>{check.id}</button> : <code>{check.id}</code>}
      {check.required !== false ? 'Required' : 'Optional'}
      {check.manual_by && <span>Manual · {check.manual_by}</span>}
    </div>
    <p><Expectation check={check}/></p>
    <Facts rows={[['Prohibited', check.prohibited], ['Evidence', check.evidence || 'Missing evidence requirement']]}/>
  </div>
}

function StepList({ steps, record, selected, select }: Pick<Props, 'record' | 'selected' | 'select'> & { steps: Step[] }) {
  const target = useRef<HTMLLIElement>(null)
  useEffect(() => {
    if (!selected.check_id) target.current?.scrollIntoView?.({ block: 'start' })
  }, [selected.step_id, selected.check_id])
  if (!steps.length) return <p className="notice">This draft has no steps.</p>
  return <ol className="suite-steps">
    {steps.map((step, index) => <li key={step.id} ref={selected.step_id === step.id ? target : undefined}
      aria-current={selected.step_id === step.id ? 'step' : undefined}>
      <div className="stack">
        <div className="row">
          <strong className="syntax-keyword">Step {index + 1}</strong>
          <code>{step.id}</code>
          {step.control && <strong>{step.control === 'pause' ? 'Pause' : 'Resume'}</strong>}
          {step.cleanup && <strong>Cleanup</strong>}
        </div>
        <p>{step.action || 'Missing action'}</p>
        <Facts rows={[
          ['Actor', step.actor || record.actor], ['Operation', step.operation || record.operation],
          ['Inputs', step.inputs?.join(', ')], ['Capture', step.captures?.join(', ')],
          ['Wait for', step.after], ['Timeout', step.timeout_ms ? step.timeout_ms + ' ms' : undefined]
        ]}/>
      </div>
      <div>
        {!step.checks?.length && <span className="muted">No check at this step</span>}
        {step.checks?.map(check => <Observation key={check.id} check={check} active={selected.check_id === check.id}
          select={() => select({ ...selected, step_id: step.id, check_id: check.id })}/>)}
      </div>
    </li>)}
  </ol>
}

// The writer and the matrix share the backend's resolved checks. An omitted
// per-variant override may still have a shared expectation or a named input.
function differences(row: ResolvedCase): Variant {
  const expected: [string, Value][] = []
  for (const step of row.steps) {
    for (const check of step.checks ?? []) {
      if (check.expected !== undefined) expected.push([check.id, check.expected])
    }
  }
  return { ...row.variant, expected: Object.fromEntries(expected) }
}

export function CaseSheet({ record, tree, endpoint, selected, select, navigate }: Props) {
  const primary = tree.suites.find(suite => suite.id === record.suite_id)
  const variants = record.variants ?? []
  const variant = variants.find(v => v.id === selected.variant)
  const query = new URLSearchParams({ case_id: record.id, revision: tree.revision })
  const resolved = useResource<ResolvedCase[]>(variants.length ? endpoint + '/resolve?' + query : null)
  const rows = useMemo(() => resolved.data?.map(differences), [resolved.data])
  const active = resolved.data?.find(row => row.variant.id === selected.variant)
  const steps = active?.steps
  const parameters = record.parameters ?? {}

  function references(folder: string, refs?: Record<string, string>) {
    if (!refs || !Object.keys(refs).length) return null
    return Object.entries(refs).map(([key, version]) => <FilePreview key={key}
      endpoint={endpoint} path={folder + '/' + key + '.json'} revision={tree.revision} label={key + ' · ' + version}/>)
  }

  return <div className="suite-sheet">
    <section className="stack">
      <h2>Guarantee</h2>
      <p className="suite-intent">{record.guarantee || 'Missing guarantee'}</p>
      <Facts rows={[
        ['Basis', record.basis || 'Missing basis'], ['Risk', record.risk || 'Missing risk'],
        ['Detection', record.failure_check && <code>{record.failure_check}</code>],
        ['Obligations', !!record.obligation_ids?.length && record.obligation_ids.map(id =>
          <button className="link mono" key={id} onClick={() => navigate('plan', { view: 'scope', object_id: id, revision: tree.revision })}>{id}</button>)],
        ['Questions', record.open_questions?.join('\n')],
        ['Scope', record.boundary || 'Missing boundary'], ['Actor', record.actor], ['Operation', record.operation],
        ['Real components', record.real_components?.join(', ')], ['Replacements', record.replacements?.join(', ')],
        ['Excluded', record.exclusions?.join(', ')],
        ['Test method', record.method ? methodName(record.method) + ' · v' + (record.method_version ?? 1) : 'Missing method'],
        ['Implementation', record.implementation ? methodName(record.implementation) + ' · v' + (record.implementation_version ?? 1) : 'Missing method']
      ]}/>
      {Object.keys(parameters).length > 0 && <>
        <h3>{['property', 'fuzz'].includes(record.method ?? '') ? 'Generated inputs' : 'Method parameters'}</h3>
        <ValuesList values={parameters}/>
      </>}
    </section>
    <section className="stack">
      <h2>Setup</h2>
      <Facts rows={[
        ['Primary suite', primary ? <button className="link" onClick={() =>
          navigate('suites', { suite: primary.id, revision: tree.revision })}>
          {primary.title} · Revision {primary.revision}
        </button> : record.suite_id + ' · Unavailable'],
        ['Suite boundary', primary?.boundary], ['Shared setup', primary?.setup],
        ['Case setup', record.setup || 'Missing setup'],
        ['Prerequisites', record.prerequisites?.join(', ')], ['Resources', record.resources?.join(', ')],
        ['Fixtures', references('fixtures', record.fixtures)], ['Rules', references('fixtures/rules', record.rules)]
      ]}/>
    </section>
    {variants.length > 1 && !resolved.loading && <VariantChooser
      variants={rows ?? variants.map(v => ({ ...v, expected: undefined }))}
      selected={selected.variant} filters={selected.filters}
      onSelect={variant => select({ ...selected, variant })} onFilter={filters => select({ ...selected, filters })}/>}
    <section className="stack">
      {variant && <>
        <h2>Variant <code>{variant.id}</code> · {variant.required === false ? 'Optional' : 'Required'}</h2>
        {variant.setup && <p>{variant.setup}</p>}
        {variant.inputs && Object.keys(variant.inputs).length > 0 && <ValuesList values={variant.inputs}/>}
      </>}
      {!variants.length && <p className="notice">This draft has no variants. Only shared expectations are shown.</p>}
      {!!variants.length && !variant && <p role="alert" className="error">Variant {selected.variant} is unavailable in this revision.{' '}
        <button className="link" onClick={() => select({ ...selected, variant: variants[0].id })}>Open {variants[0].id}</button></p>}
      {resolved.loading && <p role="status">Loading checks…</p>}
      {resolved.error && <p className="error" role="alert">{resolved.error} <button className="link" onClick={resolved.reload}>Retry</button></p>}
      {!!active?.unresolved.length && <p className="notice">Incomplete checks · {active.unresolved.join(', ')}.</p>}
      {resolved.error && <p>Only shared expectations are shown. The backend could not resolve this variant.</p>}
      {(steps || !variants.length || resolved.error) && <>
        <h2>Actions and checks</h2>
        {selected.check_id && steps && !steps.some(s => s.checks?.some(c => c.id === selected.check_id)) &&
          <p className="notice">Check {selected.check_id} is unavailable in this revision.</p>}
        <StepList steps={steps ?? record.steps ?? []} record={record} selected={selected} select={select}/>
      </>}
    </section>
    <section className="stack">
      <h2>Cleanup</h2>
      <p>{record.cleanup || 'Missing cleanup instructions'}</p>
    </section>
  </div>
}
