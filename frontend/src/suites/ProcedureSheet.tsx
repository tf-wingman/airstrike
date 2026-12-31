import { useResource } from '../api'
import type { Navigate } from '../types'
import type { Procedure, ProcedureStep, Step, Values } from './records'
import { Facts, ValuesList } from './Sheet'
import { Observation } from './CaseSheet'

interface ProcedureAction {
  source: ProcedureStep
  step: Step
  inputs: Values
  bindings: Record<string, string>
  unresolved: string[]
}

export function ProcedureSheet({ endpoint, record, revision, navigate }: {
  endpoint: string, record: Procedure, revision: string, navigate: Navigate
}) {
  const query = new URLSearchParams({ procedure_id: record.id, revision })
  const actions = useResource<ProcedureAction[]>(endpoint + '/resolve?' + query)
  return <div className="suite-sheet">
    <section className="stack">
      <h2>Journey</h2>
      <Facts rows={[
        ['Interface', record.interface], ['Final result', record.outcome], ['Replacements', record.replacements?.join(', ')],
        ['Shared setup', record.setup]
      ]}/>
    </section>
    <section className="stack">
      <h2>Steps</h2>
      <p className="muted">Only the selected checks belong to this procedure. Each source case has its own result.</p>
      {actions.error && <p role="alert" className="error">{actions.error} <button className="link" onClick={actions.reload}>Retry</button></p>}
      {actions.loading && <p role="status">Loading pinned cases…</p>}
      <ol className="suite-steps">{record.steps.map((ref, index) => {
        const action = actions.data?.[index]
        const step = action?.step
        const bindings = action?.bindings ?? ref.bindings
        return <li key={index}>
          <div className="stack">
            <h3>Step {index + 1}</h3>
            <button className="link" onClick={() => navigate('suites', {
              case_id: ref.case_id, case_revision: String(ref.revision), revision, variant: ref.variant_id, step_id: ref.step_id
            })}>{ref.case_id} · Revision {ref.revision} · {ref.variant_id} · {ref.step_id}</button>
            <Facts rows={[
              ['Before', ref.before], ['Actor', step?.actor], ['Operation', step?.operation], ['Action', step?.action],
              ['Inputs', step?.inputs?.join(', ')],
              ['Bindings', bindings && Object.entries(bindings).map(([input, output]) => input + ' ← ' + output).join('\n')],
              ['Control', step?.control], ['Wait for', step?.after],
              ['Timeout', step?.timeout_ms ? step.timeout_ms + ' ms' : undefined],
              ['Outputs', step?.captures?.join(', ')], ['After', ref.after]
            ]}/>
            {step?.cleanup && <strong>Cleanup step</strong>}
          </div>
          <div className="stack">
            {action && !!Object.keys(action.inputs).length && <ValuesList values={action.inputs}/>}
            {step?.checks?.map(check => <Observation key={check.id} check={check}/>)}
            {step && !step.checks?.length && <span className="muted">No check at this step</span>}
            {!!action?.unresolved.length && <p className="notice">Incomplete checks · {action.unresolved.join(', ')}</p>}
          </div>
        </li>
      })}</ol>
    </section>
    <section className="stack"><h2>Final cleanup</h2><p>{record.cleanup}</p></section>
  </div>
}
