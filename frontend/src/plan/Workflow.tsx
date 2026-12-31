import { seconds } from '../duration'
import { Check, Circle, CirclePause, CircleSlash, LoaderCircle, Square, X } from 'lucide-react'
import { useRef, useState, type FormEvent } from 'react'
import { pageOf, pageRows, Paging } from '../Paging'
import { api, message } from '../api'
import { requestId } from '../requestId'
import type { Navigate, Product, Profile, Settings, Stage } from '../types'
import { Facts, list } from './Records'
import './workflow.css'

const stageNames: Record<Stage, string> = {
  understand: 'Understand the product',
  inspect: 'Inspect existing tests',
  scope: 'Decide scope and methods',
  describe: 'Describe cases',
  implement: 'Implement tests',
  maintain: 'Analyze results and propose maintenance',
}
const stageOrder = Object.keys(stageNames) as Stage[]

const progressLabels: Record<Stage, string> = {
  understand: 'Product batches processed',
  inspect: 'Test batches processed',
  scope: 'Planning batches processed',
  describe: 'Case families processed',
  implement: 'Writing assignments processed',
  maintain: 'Issues reviewed',
}

const statusLabels = {
  pending: ['Pending', Circle],
  running: ['In progress', LoaderCircle],
  waiting: ['Waiting for approval', CirclePause],
  completed: ['Complete', Check],
  failed: ['Failed', X],
  stopped: ['Stopped', Square],
  skipped: ['Skipped', CircleSlash],
} as const

interface Assignment {
  id: string
  stage: Stage
  attempt: number
  status: keyof typeof statusLabels
  run_id: string | null
  instruction: string
  message: string
  completed: number
  total: number
  spent: number
  allowance: number
  base: string
  revision: string
  gaps: string[]
  active_turns: string[]
}

export interface Workflow {
  id: string
  instruction: string
  source_revision: string
  base: string
  head: string
  status: string
  created_at: string
  updated_at: string
  stages: Assignment[]
  turns: number
  budget: Settings['budget']
  settings: Settings
}

const controls = {
  start: 'Start assessment',
  approve: 'Approve and start',
  changes: 'Request changes',
  retry: 'Retry stage',
  stop: 'Stop stage',
  steer: 'Send guidance',
}

function gapRetry(item: Assignment) {
  if (item.status !== 'completed' || !item.gaps.length) return
  if (item.stage === 'scope') return {
    label: 'Reassess scope',
    detail: 'The planner receives the existing evidence and matching decisions. The selection can change.',
  }
  if (item.instruction.trim()) return
  if (item.stage === 'describe') return {
    label: 'Retry missing descriptions',
    detail: 'AirStrike keeps valid cases with unchanged inputs. It can revise invalid generated cases. It preserves user edits. Procedure links can change.',
  }
  if (item.stage === 'implement') return {
    label: 'Retry missing tests',
    detail: 'The writer keeps valid test bindings and tries to fill the gaps.',
  }
}

function changedInputs(product: Product, flow: Workflow) {
  const { id, head, source_revision, updated_at, ...settings } = product
  const keys = Object.keys(settings) as (keyof Settings)[]
  if (keys.some(key => JSON.stringify(settings[key]) !== JSON.stringify(flow.settings[key]))) {
    return { message: 'Product settings changed. Start a new assessment to use the current settings.' }
  }
  // Maintenance reviews a saved report and can examine a later source revision.
  if (source_revision !== flow.source_revision) return {
    sourceOnly: true,
    message: source_revision
      ? 'The source revision changed. Start a new assessment to update the plan or tests.'
      : 'The source revision is unavailable. Restore the source checkout and refresh the plan.',
  }
}

type Command = { action: 'start' } | {
  action: Exclude<keyof typeof controls, 'start'>
  workflow: string
  assignment: Assignment
  base: string
}

interface Props {
  product: Product
  flow?: Workflow
  profile?: Profile
  readOnly: boolean
  navigate: Navigate
  open: (view: 'operations' | 'upstream' | 'scope' | 'maintenance', revision: string) => void
  onSaved: (result: Workflow) => void
  onDirty: (dirty: boolean) => void
}

function Budget({ budget }: { budget: Settings['budget'] }) {
  return <Facts values={{
    'Test budget': `${budget.max_cases} case families · ${seconds(budget.runner_secs)} of runner time`,
    'Agent budget': `${budget.max_agent_turns} turns · ${budget.parallel} in parallel`,
    Limits: `${seconds(budget.timeout_secs)} per run · ${budget.max_bytes.toLocaleString()} bytes per output file`,
  }} />
}

function StageNotes({ stage, gaps }: Pick<Assignment, 'stage' | 'gaps'>) {
  const [page, setPage] = useState(0)
  const [search, setSearch] = useState('')
  const query = search.trim().toLowerCase()
  const range = pageRows(query ? gaps.filter(note => note.toLowerCase().includes(query)) : gaps, page)
  return <details>
    <summary>Gaps and notes · {gaps.length}</summary>
    {(search || pageOf(gaps.length - 1) > 0) && <div className="row">
      <input type="search" aria-label={'Search notes for ' + stageNames[stage]} placeholder="Search notes"
        value={search} onChange={event => { setSearch(event.target.value); setPage(0) }}/>
      <Paging label={stageNames[stage] + ' notes'} page={range} onChange={setPage}/>
    </div>}
    {range.total
      ? <ul>{range.rows.map((gap, index) => <li key={range.start + index}>{gap}</li>)}</ul>
      : <p>No matching notes.</p>}
  </details>
}

function Inputs({ product, revision }: { product: Settings; revision: string }) {
  return (
    <div className="stack">
      <Facts values={{
        Source: <code>{product.source || 'No source checkout'}</code>,
        Revision: <code>{revision || 'No source revision'}</code>,
        ...(product.inputs.length && { Inputs: product.inputs.map((entry, index) => (
          <div key={index}>{entry.kind} · {entry.location} · {entry.description}</div>
        )) }),
        Include: product.include.length ? list(product.include) : 'All permitted paths',
        Exclude: list(product.exclude),
        'Existing tests': product.inspect_tests ? 'Inspect separately' : 'Access withheld',
        'Test repository': <code>{product.tests}</code>,
        Targets: list(product.targets),
        ...(product.notes && { Constraints: product.notes }),
      }} />
      <Budget budget={product.budget} />
    </div>
  )
}

interface EditorProps {
  path: string
  command: Command
  stale: boolean
  blocked?: string
  close: (result?: Workflow) => void
  onDirty: Props['onDirty']
}

/** Keep the assignment and active turn IDs that the user saw when they opened the form. */
function CommandForm({ path, command, stale, blocked, close, onDirty }: EditorProps) {
  const [instruction, setInstruction] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const previous = useRef<{ request_id: string; instruction: string } | null>(null)
  const { action } = command
  const retry = command.action === 'retry' ? gapRetry(command.assignment) : undefined
  const required = action === 'changes' || action === 'steer'
  const disabled = stale || !!blocked || busy || (required && !instruction.trim())

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (disabled) return
    setBusy(true)
    setError('')
    try {
      const text = retry ? '' : instruction.trim()
      let result: Workflow
      if (command.action === 'start') {
        if (previous.current?.instruction !== text) {
          previous.current = { request_id: requestId(), instruction: text }
        }
        result = await api.post<Workflow>(path, previous.current)
      } else {
        const item = command.assignment
        result = await api.post<Workflow>(`${path}/${command.workflow}/control`, {
          action, stage: item.stage, instruction: text, assignment_id: item.id,
          ...(action !== 'steer' && action !== 'stop' && { base: command.base }),
          ...(action === 'steer' && { active_turns: item.active_turns }),
        })
      }
      close(result)
    } catch (cause) {
      setError(message(cause))
      setBusy(false)
    }
  }

  return (
    <form className="plan-command panel stack" onSubmit={submit}
      onKeyDown={event => { if (event.key === 'Escape' && !busy) close() }}>
      {action === 'changes' && <p>This request reopens the stage and its dependent work.</p>}
      {retry && <p>{retry.detail} Dependent stages will reopen.</p>}
      {action === 'stop' && <p>Stop the current assignment? Saved results will remain available.</p>}
      {action === 'approve' && <p>This approval starts the selected stage. Release acceptance is separate.</p>}
      {command.action !== 'start' && action !== 'steer' && action !== 'stop' &&
        <p>Test input · <code>{command.base || 'Empty repository'}</code></p>}
      {command.action === 'steer' && <p>Active agent turns that will receive this message · {command.assignment.active_turns.length}</p>}
      {action !== 'stop' && !retry && (
        <label className="field">
          {required ? 'Instructions' : 'Instructions (optional)'}
          <textarea autoFocus rows={2} value={instruction} required={required} disabled={busy}
            onChange={event => { setInstruction(event.target.value); onDirty(Boolean(event.target.value)) }} />
        </label>
      )}
      {stale && <p className="error" role="alert">The assignment changed. {retry ? 'Reopen the action.' : 'Keep a copy of your text and reopen the action.'}</p>}
      {!stale && blocked && <p role="alert">{blocked}</p>}
      {error && <p className="error" role="alert">{error}</p>}
      <div className="actions">
        <button className="primary" disabled={disabled}>{busy ? 'Sending…' : retry?.label ?? controls[action]}</button>
        <button type="button" autoFocus={action === 'stop' || !!retry} disabled={busy} onClick={() => close()}>Cancel</button>
      </div>
    </form>
  )
}

export function WorkflowView({ product, flow, profile, readOnly, navigate, open, onSaved, onDirty }: Props) {
  const [command, setCommand] = useState<Command>()
  const trigger = useRef<HTMLButtonElement | null>(null)
  const path = `/api/projects/${product.id}/workflows`
  const busy = !!command
  const preview = !flow || command?.action === 'start'
  const inputRevision = readOnly ? flow?.head ?? '' : product.head
  const exhausted = flow && flow.turns >= flow.budget.max_agent_turns
  const noTurns = 'The agent budget is spent. Start a new assessment to revise completed work.'
  const change = flow && changedInputs(product, flow)
  function begin(next: Command, button: HTMLButtonElement) {
    trigger.current = button
    setCommand(next)
  }

  function close(result?: Workflow) {
    setCommand(undefined)
    onDirty(false)
    if (result) onSaved(result)
    requestAnimationFrame(() => trigger.current?.focus())
  }

  function results(item: Assignment) {
    if (item.stage === 'describe' || item.stage === 'implement') {
      navigate('suites', { revision: item.revision })
      return
    }
    const view = item.stage === 'understand' ? 'operations' : item.stage === 'inspect' ? 'upstream'
      : item.stage === 'scope' ? 'scope' : 'maintenance'
    open(view, item.revision)
  }

  function actions(item: Assignment, blocked?: string) {
    if (!flow || readOnly) return null
    const retry = gapRetry(item)
    const control = (action: Exclude<keyof typeof controls, 'start'>, disabled = false) => {
      const reason = action === 'stop' ? undefined : blocked
      return <button className={action === 'approve' ? 'small primary' : 'small'}
        disabled={busy || !!reason || disabled} title={reason} aria-description={reason} onClick={event => begin({
          action, workflow: flow.id, assignment: item, base: inputRevision,
        }, event.currentTarget)}>
        {action === 'retry' && retry ? retry.label : controls[action]}
      </button>
    }
    switch (item.status) {
      case 'waiting': return control('approve')
      case 'failed': case 'stopped': return control('retry')
      case 'completed': return <>{retry && control('retry')}{control('changes')}</>
      case 'running': return <>{control('steer', !item.active_turns.length)}{control('stop')}</>
      default: return null
    }
  }

  return (
    <section className="stack">
      <div className="plan-workflow-head">
        <div>
          <h2>{preview ? (flow ? 'New assessment' : 'Product assessment') : 'Workflow'}</h2>
          <p className="muted">{preview
            ? 'Agents prepare draft tests. Start test runs separately in Runs.'
            : `${flow.turns} of ${flow.budget.max_agent_turns} agent turns used`}</p>
        </div>
        {!readOnly && flow?.status !== 'running' && (
          <button className={flow ? undefined : 'primary'} hidden={command?.action === 'start'} disabled={busy}
            onClick={event => begin({ action: 'start' }, event.currentTarget)}>
            {flow ? 'New assessment' : 'Start assessment'}
          </button>
        )}
      </div>
      {flow && preview && <p>Starting a new assessment makes the previous workflow read-only.</p>}
      {!busy && !readOnly && change && <p className="notice">{change.message}</p>}
      {!preview && !readOnly && exhausted && <p className="notice">{noTurns}</p>}
      {command?.action === 'start' && (
        <CommandForm path={path} command={command} stale={readOnly || flow?.status === 'running'}
          close={close} onDirty={onDirty} />
      )}
      {preview && (
        <details className="plan-inputs">
          <summary>Current product inputs and limits</summary>
          <Inputs product={product} revision={product.source_revision} />
        </details>
      )}
      {!preview && (
        <details className="plan-inputs">
          <summary>Assessment inputs and budget</summary>
          <div className="stack">
            <Inputs product={flow.settings} revision={flow.source_revision} />
            <Facts values={{
              ...(flow.instruction && { Instructions: flow.instruction }),
              'Initial tests': <code>{flow.base || 'Empty repository'}</code>,
              'Latest output': <code>{flow.head || 'No output yet'}</code>,
            }} />
          </div>
        </details>
      )}
      <ol className="plan-timeline">
        {stageOrder.map((stage, index) => {
          const item = preview ? undefined : flow.stages.find(entry => entry.stage === stage)
          // The two inventories are independent. All later stages use earlier results.
          const dependent = item && (item.status === 'completed' || item.status === 'failed' || item.status === 'stopped')
            ? flow?.stages.find(entry => entry.status === 'running' && entry.stage !== 'inspect'
              && stageOrder.indexOf(entry.stage) > index)
            : undefined
          const inputIssue = stage === 'maintain' && change?.sourceOnly ? undefined : change?.message
          const blocked = inputIssue ?? (dependent ? `Wait for “${stageNames[dependent.stage]}” to finish or stop that stage first.`
            : exhausted && item?.status === 'completed' ? noTurns : undefined)
          const [status, Icon] = statusLabels[item?.status ?? 'pending']
          const active = command && command.action !== 'start' && command.assignment.stage === stage ? command : undefined
          return (
            <li key={stage} data-status={item?.status}>
              {preview ? <span aria-hidden className="plan-step-marker plan-sequence">{index + 1}</span>
                : <Icon className="plan-step-marker" aria-hidden size={20} />}
              <div>
                <div className="plan-step">
                  <strong className="syntax-function">{stageNames[stage]}</strong>
                  <span>{item ? status : !preview ? 'Unavailable' : !profile ? 'Settings unavailable'
                    : profile.workflow[stage] ? 'Automatic' : 'Wait for me'}</span>
                  {item && <div className="actions" hidden={!!active}>{actions(item, blocked)}</div>}
                </div>
                {preview && stage === 'inspect' && (!product.source || !product.inspect_tests) && (
                  <p className="plan-stage-detail muted">Existing test access is {product.inspect_tests ? 'unavailable' : 'withheld'}.</p>
                )}
                {preview && stage === 'maintain' && <p className="plan-stage-detail muted">Requires a run report.</p>}
                {item && (
                  <div className="plan-stage-detail">
                    {item.total > 0 && <div className="row">
                      <progress aria-label={`${stageNames[stage]} · ${progressLabels[stage]}`} value={item.completed} max={item.total} />
                      {progressLabels[stage]} · {item.completed} of {item.total}
                    </div>}
                    {item.status === 'running' && item.allowance > 0 && (
                      <p className="muted">
                        {item.active_turns.length} active {item.active_turns.length === 1 ? 'agent' : 'agents'}
                        {' · '}{item.spent} of {item.allowance} stage turns used
                      </p>
                    )}
                    {item.message && <p className="muted">{item.status === 'running' && 'Live update · '}{item.message}</p>}
                    {flow && item.status === 'waiting' && (
                      <div className="row">
                        {stage === 'scope' && <>
                          <button className="link" onClick={() => open('operations', inputRevision)}>Product behavior</button>
                          <button className="link" onClick={() => open('upstream', inputRevision)}>Existing tests</button>
                        </>}
                        {stage === 'describe' && <button className="link" onClick={() => open('scope', inputRevision)}>Scope decisions</button>}
                        {stage === 'implement' && <button className="link" onClick={() => navigate('suites', { revision: inputRevision })}>
                          Case descriptions
                        </button>}
                      </div>
                    )}
                    {item.instruction && <details><summary>Instructions</summary><p>{item.instruction}</p></details>}
                    {item.gaps.length > 0 && <StageNotes key={item.id} stage={stage} gaps={item.gaps}/>}
                    <div className="row">
                      {item.attempt > 1 && <span>Attempt {item.attempt}</span>}
                      {item.revision && <button className="link" onClick={() => results(item)}>
                        Saved output · <span className="syntax-string">{item.revision.slice(0, 10)}</span>
                      </button>}
                      {item.run_id && <button className="link" onClick={() => navigate('runs', { run: item.run_id! })}>Run evidence</button>}
                    </div>
                  </div>
                )}
                {active && (
                  <CommandForm path={path} command={active} close={close} onDirty={onDirty}
                    blocked={active.action === 'stop' ? undefined : blocked}
                    stale={readOnly || item?.id !== active.assignment.id || item.status !== active.assignment.status
                      || (active.action === 'retry' && item.status === 'completed' && !gapRetry(item))
                      || (active.action !== 'steer' && active.action !== 'stop' && inputRevision !== active.base)
                      || (active.action === 'steer' && item.active_turns.join() !== active.assignment.active_turns.join())} />
                )}
              </div>
            </li>
          )
        })}
      </ol>
      <div className="row plan-settings">
        <button className="link" onClick={() => navigate('profile')}>Workflow settings in My Profile</button>
        <button className="link" onClick={() => navigate('projects', { action: 'edit', id: product.id })}>
          Edit settings for the next assessment
        </button>
      </div>
    </section>
  )
}
