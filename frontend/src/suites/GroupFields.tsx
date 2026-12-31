import { useState } from 'react'
import { Plus } from 'lucide-react'
import { useResource } from '../api'
import { parseJson } from '../json'
import type { DraftLink, DraftProcedure } from './draft'
import type { CaseRecord, Suite, Tree } from './records'
import type { AssetFile } from './Sheet'
import { Fields, Lines, RowControls, Text } from './Fields'

export function SuiteFields({ value, set, tree }: { value: Suite, set: (value: Suite) => void, tree: Tree }) {
  const [search, setSearch] = useState('')
  const members = new Set(value.case_ids)
  const visible = tree.cases.filter(c => (c.title + ' ' + c.id).toLowerCase().includes(search.toLowerCase()))
  return <>
    <Text label="Purpose" required multiline value={value.purpose} set={purpose => set({ ...value, purpose })}/>
    <Text label="Test boundary" required multiline value={value.boundary} set={boundary => set({ ...value, boundary })}/>
    <Text label="Shared setup" required multiline value={value.setup} set={setup => set({ ...value, setup })}/>
    <section className="stack">
      <h2>Case membership</h2>
      {!tree.cases.length ? <p>Save the suite to start adding cases.</p> : <>
        <p className="muted">A case can appear in several suites. Change its primary suite in the case editor.</p>
        <Text label="Find a case" value={search} set={setSearch}/>
        <div className="suite-pick">
          {!visible.length && <p>No matching cases.</p>}
          {visible.map(c => {
            const primary = c.suite_id === value.id
            return <label key={c.id} className="row">
              <input type="checkbox" name="Case membership" checked={primary || members.has(c.id)} disabled={primary}
                onChange={e => set({ ...value, case_ids: e.target.checked
                  ? [...value.case_ids, c.id] : value.case_ids.filter(id => id !== c.id) })}/>
              <code>{c.id}</code>{c.title}{primary && <strong>Primary</strong>}
            </label>
          })}
        </div>
      </>}
    </section>
  </>
}

function pinned(file: AssetFile | undefined): { source?: CaseRecord, error?: string } {
  if (!file) return {}
  try {
    const record = parseJson(file.content, 'response') as CaseRecord
    if (Array.isArray(record.steps) && Array.isArray(record.variants)) return { source: record }
  } catch (error) {
    if (error instanceof RangeError) return { error: error.message }
  }
  return { error: 'Invalid case revision.' }
}

function ProcedureFieldsRow({ link, set, tree, endpoint }: {
  link: DraftLink, set: (link: DraftLink) => void, tree: Tree, endpoint: string
}) {
  const current = tree.cases.find(c => c.id === link.case_id)
  const past = !!link.case_id && link.revision > 0 && current?.revision !== link.revision
  const query = new URLSearchParams({ path: 'cases/' + link.case_id + '.json', case_revision: String(link.revision), revision: tree.revision })
  const asset = useResource<AssetFile>(past ? endpoint + '/assets?' + query : null)
  const { source, error } = past ? pinned(asset.data) : { source: current }
  const step = source?.steps?.find(s => s.id === link.step_id)

  function changeCase(id: string) {
    const record = tree.cases.find(c => c.id === id)
    const steps = record?.steps ?? []
    const variants = record?.variants ?? []
    set({ ...link, case_id: id, revision: record?.revision ?? 1,
      step_id: steps.length === 1 ? steps[0].id : '', variant_id: variants.length === 1 ? variants[0].id : '' })
  }

  return <>
    <div className="suite-columns">
      <label className="field">Case *
        <select name="Source case" required value={link.case_id} onChange={e => changeCase(e.target.value)}>
          <option value="">Select a case</option>
          {!current && link.case_id && <option value={link.case_id}>{link.case_id} · historical</option>}
          {tree.cases.map(c => <option key={c.id} value={c.id}>{c.title} · {c.id}</option>)}
        </select>
      </label>
      <label className="field">Case revision *
        <input name="Case revision" type="number" min={1} required value={link.revision || ''}
          onChange={e => set({ ...link, revision: Number(e.target.value) })}/>
      </label>
      <label className="field">Variant *
        <select name="Variant" required value={link.variant_id} onChange={e => set({ ...link, variant_id: e.target.value })}>
          <option value="">Select a variant</option>
          {source?.variants?.map(v => <option key={v.id}>{v.id}</option>)}
        </select>
      </label>
      <label className="field">Case step *
        <select name="Case step" required value={link.step_id} onChange={e => set({ ...link, step_id: e.target.value })}>
          <option value="">Select a step</option>
          {source?.steps?.map(s => <option key={s.id} value={s.id}>{s.id} · {s.action}</option>)}
        </select>
      </label>
      <Text label="Starting state" required value={link.before} set={before => set({ ...link, before })}/>
      <Text label="Ending state" required value={link.after} set={after => set({ ...link, after })}/>
    </div>
    {asset.loading && <p role="status">Loading the pinned case…</p>}
    {(asset.error || error) && <p className="error" role="alert">{asset.error || error}</p>}
    {!!step?.captures?.length && <p>Outputs · {step.captures.join(', ')}</p>}
    <Fields title="Input bindings" nameLabel="Input" valueLabel="Earlier output" entries={link.bindings}
      names={step?.inputs} set={bindings => set({ ...link, bindings })}/>
  </>
}

export function ProcedureFields({ endpoint, tree, value, set }: {
  endpoint: string, tree: Tree, value: DraftProcedure, set: (value: DraftProcedure) => void
}) {
  const steps = value.steps
  const append = () => set({ ...value, steps: [...steps, {
    case_id: '', revision: 1, variant_id: '', step_id: '', before: steps.at(-1)?.after ?? '', after: '', bindings: []
  }] })
  return <>
    <Text label="Starting interface" required value={value.interface} set={name => set({ ...value, interface: name })}/>
    <Text label="Final observable result" required value={value.outcome} set={outcome => set({ ...value, outcome })}/>
    <Lines label="Replaced services" values={value.replacements} set={replacements => set({ ...value, replacements })}/>
    <Text label="Shared setup" required multiline value={value.setup} set={setup => set({ ...value, setup })}/>
    <section className="stack">
      <h2>Procedure steps</h2>
      <p className="muted">Match each starting state to the previous ending state. Refer to earlier outputs by step number and name, such as <code>1.document</code>. Review bindings after reordering.</p>
      {steps.map((link, index) => <div className="stack suite-nested" key={index}>
        <div className="row suite-row-title">
          <h3>Step {index + 1}</h3>
          <RowControls label={'step ' + (index + 1)} index={index} ordered rows={steps} set={steps => set({ ...value, steps })}/>
        </div>
        <ProcedureFieldsRow link={link} tree={tree} endpoint={endpoint}
          set={next => set({ ...value, steps: steps.with(index, next) })}/>
        {index > 0 && link.before !== steps[index - 1].after &&
          <p className="notice">The preceding step ends in a different state.</p>}
      </div>)}
      <button type="button" onClick={append}><Plus/>Add step</button>
    </section>
    <Text label="Final cleanup" required multiline value={value.cleanup} set={cleanup => set({ ...value, cleanup })}/>
  </>
}
