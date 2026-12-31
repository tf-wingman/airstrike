import { useState, type ComponentProps } from 'react'
import { Plus } from 'lucide-react'
import { useResource } from '../api'
import { JsonLiteral } from '../theme/JsonLiteral'
import type { Params } from '../types'
import type { DraftCase, DraftCheck, DraftStep, DraftVariant } from './draft'
import type { Tree, Values } from './records'
import { Fields, Lines, RowControls, Text } from './Fields'

interface Option { id: string, version: number, title: string }
interface Catalog {
  methods: (Option & { instructions: string, required: string[], example: Values })[]
  implementations: (Option & { methods: string[] })[]
}

interface Editor<T> { value: T, set: (value: T) => void }

// Editing the first character of a new ID must not collapse the open section.
function Group({ open, ...props }: ComponentProps<'details'>) {
  const [initial] = useState(open)
  return <details open={initial} {...props}/>
}

function Methods({ value, set }: Editor<DraftCase>) {
  const catalog = useResource<Catalog>('/api/catalog')
  const methods = catalog.data?.methods ?? []
  const method = methods.find(m => m.id === value.method)
  const implementations = catalog.data?.implementations ?? []
  const missing = method?.required.filter(key => !value.parameters.some(f => f.name === key)) ?? []

  return <section className="stack">
    <h2 data-part="Method" tabIndex={-1}>Method</h2>
    {catalog.error && <p role="alert" className="error">{catalog.error} <button type="button" className="link" onClick={catalog.reload}>Retry</button></p>}
    <div className="suite-columns">
      <label className="field">Test method
        <select name="Test method" value={value.method ?? ''} onChange={e => set({ ...value, method: e.target.value,
          method_version: methods.find(m => m.id === e.target.value)?.version ?? 1 })}>
          <option value="">Undecided</option>
          {value.method && !method && <option>{value.method}</option>}
          {methods.map(m => <option key={m.id} value={m.id}>{m.title} · v{m.version}</option>)}
        </select>
      </label>
      <label className="field">Implementation method
        <select name="Implementation method" value={value.implementation ?? ''} onChange={e => set({ ...value, implementation: e.target.value,
          implementation_version: implementations.find(m => m.id === e.target.value)?.version ?? 1 })}>
          <option value="">Undecided</option>
          {value.implementation && !implementations.some(m => m.id === value.implementation) && <option>{value.implementation}</option>}
          {implementations.map(m => <option key={m.id} value={m.id} disabled={!!method && !m.methods.includes(method.id)}>
            {m.title} · v{m.version}
          </option>)}
        </select>
      </label>
    </div>
    {method && <p className="muted">{method.instructions}</p>}
    {!!missing.length && <button type="button" className="small" onClick={() => set({
      ...value, parameters: [...value.parameters, ...missing.map(name => ({ name, text: '' }))]
    })}><Plus/>Add required names · {missing.join(', ')}</button>}
    {method && Object.keys(method.example).length > 0 &&
      <details><summary>Example parameters</summary><JsonLiteral block>{JSON.stringify(method.example, null, 2)}</JsonLiteral></details>}
    <Fields title="Parameters" entries={value.parameters} names={method?.required} set={parameters => set({ ...value, parameters })}/>
  </section>
}

function VariantFields({ value, set, inputs, checks }: Editor<DraftVariant> & { inputs: string[], checks: string[] }) {
  return <>
    <Text label="Variant ID" required value={value.id} set={id => set({ ...value, id })}/>
    <label className="row"><input type="checkbox" name="Required variant" checked={value.required !== false}
      onChange={e => set({ ...value, required: e.target.checked })}/>Required variant</label>
    <Text label="Extra setup or reset" value={value.setup} set={setup => set({ ...value, setup })}/>
    <Fields title="Inputs" entries={value.inputs} names={inputs} set={inputs => set({ ...value, inputs })}/>
    <Fields title="Expected results" nameLabel="Check ID" entries={value.expected} names={checks}
      set={expected => set({ ...value, expected })}/>
  </>
}

function CheckFields({ value, set }: Editor<DraftCheck>) {
  return <>
    <div className="suite-columns">
      <Text label="Check ID" required value={value.id} set={id => set({ ...value, id })}/>
      <Text label="Observed field" value={value.observed} set={observed => set({ ...value, observed })}/>
      <Text label="Comparison" value={value.comparison} set={comparison => set({ ...value, comparison })}
        choices={['eq', 'ne', 'lt', 'le', 'gt', 'ge', 'contains', 'matches', 'manual', 'judgment']}
        hint="Manual and judgment require a person."/>
      <Text label="Shared expectation" value={value.expected} set={expected => set({ ...value, expected })}
        hint="Use a JSON value or leave blank for variant results."/>
      <Text label="Unit" value={value.unit} set={unit => set({ ...value, unit })}/>
      <label className="field">Tolerance
        <input name="Tolerance" type="number" step="any" min={0} value={value.tolerance ?? ''}
          onChange={e => set({ ...value, tolerance: e.target.value === '' ? undefined : Number(e.target.value) })}/>
      </label>
      <Text label="Evidence" value={value.evidence} set={evidence => set({ ...value, evidence })}/>
      <Text label="Prohibited effect" value={value.prohibited} set={prohibited => set({ ...value, prohibited })}/>
    </div>
    <Text label="Person responsible for manual review" value={value.manual_by} set={manual_by => set({ ...value, manual_by })}/>
    <label className="row"><input name="Required check" type="checkbox" checked={value.required !== false}
      onChange={e => set({ ...value, required: e.target.checked })}/>Required check</label>
  </>
}

function StepFields({ value, set }: Editor<DraftStep>) {
  return <>
    <Text label="Step ID" required value={value.id} set={id => set({ ...value, id })}/>
    <Text label="Action" multiline value={value.action} set={action => set({ ...value, action })}/>
    <div className="suite-columns">
      <Text label="Actor override" value={value.actor} set={actor => set({ ...value, actor })}/>
      <Text label="Operation override" value={value.operation} set={operation => set({ ...value, operation })}/>
      <Lines label="Input names" values={value.inputs} set={inputs => set({ ...value, inputs })}/>
      <Lines label="Captured outputs" values={value.captures} set={captures => set({ ...value, captures })}/>
      <Text label="Completion event" value={value.after} set={after => set({ ...value, after })}/>
      <label className="field">Timeout in milliseconds
        <input name="Timeout" type="number" min={1} value={value.timeout_ms || ''}
          onChange={e => set({ ...value, timeout_ms: Number(e.target.value) })}/>
      </label>
      <label className="field">Sequence control
        <select name="Sequence control" value={value.control ?? ''} onChange={e => set({ ...value, control: e.target.value as DraftStep['control'] })}>
          <option value="">None</option><option value="pause">Pause</option><option value="resume">Resume</option>
        </select>
      </label>
      <label className="row"><input name="Cleanup step" type="checkbox" checked={!!value.cleanup}
        onChange={e => set({ ...value, cleanup: e.target.checked })}/>Cleanup step</label>
    </div>
    {value.checks.map((check, i) => <div key={i} className="suite-nested stack" data-check={check.id}>
      <div className="row suite-row-title">
        <h3>Check {i + 1}</h3>
        <RowControls label={'check ' + (i + 1)} rows={value.checks} index={i} set={checks => set({ ...value, checks })}/>
      </div>
      <CheckFields value={check} set={next => set({ ...value, checks: value.checks.with(i, next) })}/>
    </div>)}
    <button type="button" onClick={() => set({ ...value, checks: [...value.checks,
      { id: '', observed: '', comparison: 'eq', evidence: '', expected: '' }] })}><Plus/>Add check</button>
  </>
}

export function CaseFields({ tree, value, set, selected }: Editor<DraftCase> & { tree: Tree, selected?: Params }) {
  const checks = value.steps.flatMap(s => s.checks)
  const inputs = [...new Set(value.steps.flatMap(s => s.inputs ?? []))]
  return <>
    <label className="field">Primary suite *
      <select required name="Primary suite" value={value.suite_id} onChange={e => set({ ...value, suite_id: e.target.value })}>
        <option value="">Select a suite</option>
        {tree.suites.map(s => <option key={s.id} value={s.id}>{s.title} · {s.id}</option>)}
      </select>
    </label>
    <section className="stack">
      <h2 data-part="Intent" tabIndex={-1}>Intent</h2>
      <Text label="Guarantee" multiline value={value.guarantee} set={guarantee => set({ ...value, guarantee })}/>
      <Text label="Basis" multiline value={value.basis} set={basis => set({ ...value, basis })}/>
      <Text label="Risk" multiline value={value.risk} set={risk => set({ ...value, risk })}/>
      <Text label="Check that exposes the failure" value={value.failure_check} choices={value.steps.filter(s => !s.cleanup).flatMap(s => s.checks.filter(c => c.required !== false).map(c => c.id))}
        set={failure_check => set({ ...value, failure_check })} hint="Use a required behavior check ID."/>
      <div className="suite-columns">
        <Lines label="Obligation IDs" values={value.obligation_ids} set={obligation_ids => set({ ...value, obligation_ids })}/>
        <Lines label="Open questions" values={value.open_questions} set={open_questions => set({ ...value, open_questions })}/>
      </div>
    </section>
    <section className="stack">
      <h2 data-part="Scope" tabIndex={-1}>Scope</h2>
      <div className="suite-columns">
        <Text label="Actor" value={value.actor} set={actor => set({ ...value, actor })}/>
        <Text label="Operation" value={value.operation} set={operation => set({ ...value, operation })}/>
        <Text label="Test boundary" multiline value={value.boundary} set={boundary => set({ ...value, boundary })}/>
        <Lines label="Real components" values={value.real_components} set={real_components => set({ ...value, real_components })}/>
        <Lines label="Replacements" values={value.replacements} set={replacements => set({ ...value, replacements })}/>
        <Lines label="Exclusions" values={value.exclusions} set={exclusions => set({ ...value, exclusions })}/>
      </div>
    </section>
    <Methods value={value} set={set}/>
    <section className="stack">
      <h2 data-part="Setup" tabIndex={-1}>Setup</h2>
      <Text label="Starting state" multiline value={value.setup} set={setup => set({ ...value, setup })}/>
      <div className="suite-columns">
        <Lines label="Prerequisites" values={value.prerequisites} set={prerequisites => set({ ...value, prerequisites })}/>
        <Lines label="Resources" values={value.resources} set={resources => set({ ...value, resources })}/>
      </div>
      <Fields title="Fixtures" nameLabel="Fixture ID" valueLabel="Version" entries={value.fixtures} set={fixtures => set({ ...value, fixtures })}/>
      <Fields title="Rules" nameLabel="Rule ID" valueLabel="Version" entries={value.rules} set={rules => set({ ...value, rules })}/>
    </section>
    <section className="stack">
      <h2 data-part="Variants" tabIndex={-1}>Variants</h2>
      <p className="muted">Quote text in JSON values. The value <JsonLiteral>null</JsonLiteral> is explicit. Set each expectation here or on the shared check.</p>
      {value.variants.map((v, i) => <Group key={i} open={!v.id || value.variants.length === 1 || v.id === selected?.variant} data-variant={v.id}>
        <summary>Variant {i + 1} · {v.id || 'New'}</summary>
        <div className="stack suite-nested">
          <RowControls label={'variant ' + (i + 1)} rows={value.variants} index={i} set={variants => set({ ...value, variants })}/>
          <VariantFields value={v} inputs={inputs} checks={checks.filter(c => !c.expected).map(c => c.id)}
            set={next => set({ ...value, variants: value.variants.with(i, next) })}/>
        </div>
      </Group>)}
      <button type="button" onClick={() => set({ ...value, variants: [...value.variants, { id: '', inputs: [], expected: [] }] })}>
        <Plus/>Add variant
      </button>
    </section>
    <section className="stack">
      <h2 data-part="Actions and checks" tabIndex={-1}>Actions and checks</h2>
      <p className="muted">A shared expectation may reference an input, a prior output or a pinned rule.{' '}
        <JsonLiteral>{'{"$input":"name"}'}</JsonLiteral> · <JsonLiteral>{'{"$output":"read.name"}'}</JsonLiteral> · <JsonLiteral>{'{"$rule":"format"}'}</JsonLiteral>
      </p>
      {value.steps.map((step, i) => <Group key={i} data-step={step.id}
        open={!step.id || value.steps.length === 1 || step.id === selected?.step_id || step.checks.some(c => c.id === selected?.check_id)}>
        <summary>Step {i + 1} · {step.id || 'New'} · {step.checks.length} {step.checks.length === 1 ? 'check' : 'checks'}</summary>
        <div className="stack suite-nested">
          <RowControls label={'step ' + (i + 1)} ordered rows={value.steps} index={i} set={steps => set({ ...value, steps })}/>
          <StepFields value={step} set={next => set({ ...value, steps: value.steps.with(i, next) })}/>
        </div>
      </Group>)}
      <button type="button" onClick={() => set({ ...value, steps: [...value.steps, { id: '', action: '', checks: [] }] })}>
        <Plus/>Add step
      </button>
    </section>
    <Text label="Cleanup" part="Cleanup" multiline value={value.cleanup} set={cleanup => set({ ...value, cleanup })}/>
  </>
}
