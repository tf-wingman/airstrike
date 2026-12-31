import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { CalendarClock, Play } from 'lucide-react'
import { api, ApiError, message, useResource } from '../api'
import { requestId } from '../requestId'
import type { PageProps, Target } from '../types'
import type { Tree } from '../suites/records'
import { Cases, choiceId, choices, runnerName, type Choice } from './Cases'
import { Issues } from './Overview'
import { count, isProcedure, projectPath, purposes, schedulePath, type Schedule, type ScheduleInput, type Selection } from './campaign'
import './setup.css'

function ProductInputs({ product }: Pick<PageProps, 'product'>) {
  return <section aria-label="Product inputs" data-private>
    <p><strong>Source</strong> · {product.source
      ? <><code title={product.source_revision}>{product.source_revision.slice(0, 12) || 'Revision unavailable'}</code>
        {' · '}<code>{product.source}</code></>
      : 'No source checkout'}</p>
    {product.inputs.map(({ kind, location }, index) => <p key={index}>
      <strong>{kind[0].toUpperCase() + kind.slice(1)}</strong> · <code>{location}</code>
    </p>)}
    {product.inputs.some(input => input.kind !== 'documentation') &&
      <p className="muted">Service and application addresses do not grant network access.
        Runners can use only local packages supplied by the operator.</p>}
  </section>
}

export function Setup(props: PageProps) {
  const { product, params, navigate, refreshKey } = props
  const base = projectPath(product.id)
  const scheduled = params.action === 'schedule'
  const [revision, setRevision] = useState(scheduled ? '' : params.revision)
  const tree = useResource<Tree>(base + '/tree' + (revision ? '?' + new URLSearchParams({ revision }) : ''), refreshKey)
  // Keep the manual selection mounted while loading a requested revision.
  // Background refreshes may update review decisions, but cannot switch designs.
  const [snapshot, setSnapshot] = useState<Tree>()
  useEffect(() => {
    if (!scheduled && tree.data && (!snapshot || tree.data.revision === (revision || snapshot.revision))) {
      setSnapshot(tree.data)
    }
  }, [scheduled, tree.data, snapshot, revision])
  const visible = scheduled ? tree.data : snapshot ?? tree.data
  const head = tree.data?.head ?? tree.data?.revision
  const changed = !scheduled && !!head && !!visible && head !== visible.revision
  const targets = useResource<Target[]>('/api/targets', refreshKey)
  const schedules = useResource<Schedule[]>(params.schedule ? base + '/schedules' : null, refreshKey)
  const existing = schedules.data?.find(item => item.id === params.schedule)
  const back = () => navigate('runs', scheduled ? { view: 'schedules' } : {})
  const failure = tree.error || targets.error || schedules.error ||
    (params.schedule && schedules.data && !existing ? 'Schedule unavailable.' : null)

  return <div className="page run-setup">
    <header className="page-header">
      <div>
        <h1>{scheduled ? (existing ? 'Edit schedule' : 'New schedule') : 'New run'}</h1>
        <p className="muted">{product.name} · {scheduled ? 'Uses the latest test revision when due.' :
          'Tests ' + (visible?.revision?.slice(0, 12) || 'unavailable')}</p>
      </div>
      <button onClick={back}>Cancel</button>
    </header>
    {!scheduled && <ProductInputs product={product} />}
    {changed && <p className="notice" role="alert">Tests changed. Review the latest revision before starting a run.{' '}
      <button className="link" disabled={tree.loading} onClick={() => setRevision(head)}>Load latest tests</button>
    </p>}
    {failure && <p role="alert" className="error">{failure}{' '}
      <button className="link" onClick={() => { tree.reload(); targets.reload(); schedules.reload() }}>Refresh</button>
    </p>}
    {visible && targets.data && (!params.schedule || existing)
      ? <Editor key={params.schedule} {...props} tree={visible} targets={targets.data} existing={existing} scheduled={scheduled}
          stale={!!failure || changed || tree.loading || targets.loading || schedules.loading} />
      : !failure && <p role="status">Loading tests and targets…</p>}
  </div>
}

interface EditorProps extends PageProps {
  tree: Tree
  targets: Target[]
  scheduled: boolean
  existing?: Schedule
  stale: boolean
}

function Editor({ tree, targets, scheduled, existing: schedule, stale, product, params, navigate, setContext, refresh }: EditorProps) {
  const base = projectPath(product.id)
  // Background refreshes must not advance the revision of an open form.
  const [existing] = useState(schedule)
  const [hosts, setHosts] = useState(existing?.selection.targets ?? [])
  const available = useMemo(() => targets.filter(target => product.targets.includes(target.id)), [targets, product.targets])
  const rows = useMemo(() => choices(tree, hosts.length
    ? available.filter(target => hosts.includes(target.id)) : available), [tree, hosts, available])
  const [selected, setSelected] = useState<Choice[]>(() => {
    if (existing) return existing.selection.selected
    if (params.case_id && params.variant) return [{ case_id: params.case_id, variant_id: params.variant }]
    return rows.filter(row => row.choice.case_id === params.case_id).map(row => row.choice)
  })
  const [purpose, setPurpose] = useState<Selection['purpose'] | ''>(existing?.selection.purpose ?? '')
  const [filters, setFilters] = useState<Record<string, string>>({})
  const [dirty, setDirty] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [conflict, setConflict] = useState(false)
  const request = useRef('')
  const allTargets = available.every(target => hosts.includes(target.id))
  const sharedRunners = available.length > 1 &&
    available.every(target => target.runners.join() === available[0].runners.join())
  const ids = new Set(rows.map(row => row.id))
  const missing = selected.filter(choice => !ids.has(choiceId(choice)))
  const absent = hosts.filter(id => !available.some(target => target.id === id))
  const hasMissing = missing.length + absent.length > 0
  const selectedIds = new Set(selected.map(choiceId))
  const draft = rows.some(row => selectedIds.has(row.id) && !row.procedure && !row.accepted)
  const procedures = selected.filter(item => isProcedure(item.case_id)).length
  const caseCount = new Set(selected.map(item => item.case_id)).size
  const overBudget = caseCount > product.budget.max_cases
  const ready = !busy && !stale && !hasMissing && !overBudget && hosts.length && selected.length && purpose
  const single = selected.length === 1 ? rows.find(row => selectedIds.has(row.id)) : undefined

  useEffect(() => {
    request.current = ''
    setError('')
    setConflict(false)
  }, [tree.revision, product.source_revision])

  useEffect(() => {
    setContext({ object_id: single?.source || existing?.id, revision: tree.revision,
      case_id: single?.procedure ? undefined : single?.choice.case_id,
      variant: single?.choice.variant_id, filters, dirty: scheduled && dirty })
  }, [setContext, existing?.id, tree.revision, single, filters, scheduled, dirty])

  function changed() {
    request.current = ''
    setDirty(true)
    setError('')
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!ready || !purpose) return
    const editor = event.currentTarget
    setBusy(true)
    setError('')
    const selection = { purpose, selected, targets: hosts }
    try {
      if (scheduled) {
        const form = new FormData(editor)
        const input: ScheduleInput = {
          name: String(form.get('name')).trim(), selection, cron: String(form.get('cron')).trim(),
          timezone: String(form.get('timezone')).trim(), enabled: form.has('enabled'),
        }
        if (existing) await api.put(schedulePath(base, existing), input)
        else await api.post(base + '/schedules', input)
        if (!editor.isConnected) return
        setContext({ dirty: false })
        navigate('runs', { view: 'schedules' })
      } else {
        request.current ||= requestId()
        const run = await api.post<{ id: string }>(base + '/runs', {
          base: tree.revision, expected_source_revision: product.source_revision,
          request_id: request.current, ...selection,
        })
        if (editor.isConnected) navigate('runs', { run: run.id })
      }
    } catch (reason) {
      setError(message(reason))
      setConflict(reason instanceof ApiError && reason.status === 409)
    } finally {
      setBusy(false)
    }
  }

  return <form className="stack" onSubmit={submit}>
    <fieldset className="run-fields stack" disabled={busy}>
      {scheduled && <div className="run-timing" onChange={changed}>
        <label className="field">Schedule name
          <input required maxLength={128} name="name" defaultValue={existing?.name} />
        </label>
        <label className="field">Cron expression
          <input required className="mono" name="cron" defaultValue={existing?.cron} placeholder="0 2 * * *" />
        </label>
        <label className="field">Time zone
          <input required name="timezone" list="run-zones" defaultValue={existing?.timezone || Intl.DateTimeFormat().resolvedOptions().timeZone} />
          <datalist id="run-zones">
            <option value="UTC" />
            {Intl.supportedValuesOf('timeZone').map(zone => <option key={zone} value={zone} />)}
          </datalist>
        </label>
        <label className="row"><input type="checkbox" name="enabled" defaultChecked={existing?.enabled ?? false} />Enabled</label>
        <p className="muted">Use minute, hour, day, month and weekday. <code>0 2 * * *</code> runs daily at 02:00 in this time zone.</p>
      </div>}
      <label className="field run-purpose">Run purpose
        <select required value={purpose} onChange={event => { changed(); setPurpose(event.target.value as Selection['purpose']) }}>
          <option value="" disabled>Choose a purpose</option>
          {Object.entries(purposes).map(([id, title]) => <option key={id} value={id}>{title}</option>)}
        </select>
      </label>
      <section>
        <div className="row">
          <h2>Targets and builds</h2>
          {available.length > 1 && <button type="button" className="link" onClick={() => {
            changed()
            setHosts([...absent, ...(allTargets ? [] : available.map(target => target.id))])
          }}>{allTargets ? 'Clear targets' : 'Select all targets'}</button>}
        </div>
        {sharedRunners && <p className="muted">{available[0].runners.length
          ? 'All targets support ' + available[0].runners.map(runnerName).join(', ') + '.'
          : 'All targets are manual only.'}</p>}
        {!available.length && <p className="notice">No authorized targets.{' '}
          <button type="button" className="link" onClick={() => navigate('projects', { action: 'edit', id: product.id })}>
            Open product settings
          </button>
        </p>}
        <div className="run-targets">
          {available.map(target => <label key={target.id}>
            <input type="checkbox" checked={hosts.includes(target.id)} onChange={event => {
              changed()
              setHosts(event.target.checked ? [...hosts, target.id] : hosts.filter(id => id !== target.id))
            }} />
            <span><strong>{target.id}</strong> · {target.build || 'Build unknown'}
              {!sharedRunners && <small className="muted">{target.runners.map(runnerName).join(' · ') || 'Manual only'}</small>}</span>
          </label>)}
        </div>
      </section>
      {hasMissing && <div className="error" role="alert">
        <Issues title="Unavailable selections" items={[...absent, ...missing.map(choiceId)]} inline />
        <button type="button" onClick={() => {
          changed()
          setSelected(selected.filter(choice => ids.has(choiceId(choice))))
          setHosts(hosts.filter(id => !absent.includes(id)))
        }}>Remove unavailable items</button>
      </div>}
      {!!tree.issues?.length && <div className="notice">
        <Issues title="Repository issues" items={tree.issues} />
      </div>}
      <Cases tree={tree} rows={rows} selected={selected} onChange={items => { changed(); setSelected(items) }} onFilters={setFilters} />
    </fieldset>
    {error && <p className="error" role="alert">{error}{' '}
      {conflict && (existing
        ? <button type="button" className="link" onClick={() => navigate('runs', { view: 'schedules' })}>Back to schedules</button>
        : <button type="button" className="link" disabled={stale} onClick={refresh}>Refresh selection</button>)}
    </p>}
    <footer className="run-submit">
      <div>
        <strong>{product.name}</strong> · Test IDs {caseCount}/{product.budget.max_cases} · {count(selected.length - procedures, 'variant')}
        {procedures > 0 && ' · ' + count(procedures, 'procedure')} ·{' '}
        <span title={hosts.join(', ')}>{hosts.length > 2 ? count(hosts.length, 'target') : hosts.join(', ') || 'Select a target'}</span>
        {scheduled && dirty && <span> · Unsaved</span>}
        {overBudget ? <p role="alert">The selection exceeds the case limit.</p> :
          draft && <p className="muted">Release evidence requires acceptance of the exact design.</p>}
      </div>
      <button className="primary" disabled={!ready}>
        {scheduled ? <CalendarClock aria-hidden="true" /> : <Play aria-hidden="true" />}
        {scheduled ? 'Save schedule' : 'Run now'}
      </button>
    </footer>
  </form>
}
