import { useEffect, useMemo, useState } from 'react'
import { LoaderCircle, Play, RefreshCw } from 'lucide-react'
import type { Coverage, Definition, Labels, LaunchScope, Plan, SpecMatrix } from '../../generated'
import { Button, Dialog, Field, Notice, errorMessage } from '../../ui'
import { useMatrixDrafts } from '../matrix/drafts'
import { matchesCase, matchesFilters } from '../matrix/case-link'
import { matchesExpectation, productLookup } from '../matrix/product'
import { useWorkspace, type Selection } from '../../workspace'
import { sliceLabel } from '../execution/summary'
import { Selection as Filter } from '../resources/editor'
import { policyHints, policyNames } from '../resources/records'
import { PlanPreview } from './plan'
import { SliceFields } from './SliceFields'
import { effectivePolicy, initialScope, invalidScope, maxNumber, verifyPreview } from './scope'
import './launch.css'

const policies = Object.keys(policyNames) as Coverage[]

// Products expose the selected domains without expanding them. The server
// resolves compatibility, dependencies and placement for the final scope.
function choices(definition: Definition, matrix?: SpecMatrix, variant?: Labels) {
  const enabled = definition.cases.filter((item) => !item.disabled)
  const hosts = definition.hosts.filter((h) => h.test && !h.disabled)
  if (!matrix)
    return {
      dimensions: definition.dimensions,
      behaviors: definition.behaviors,
      cases: enabled,
      hosts,
      ticked: 0,
    }

  const columns = new Set<string>()
  const values = new Map(matrix.dimensions.map((key) => [key, new Set<string>()]))
  let ticked = 0
  const product = productLookup(definition, matrix)
  const selected = variant && product?.row(variant)
  if (product) {
    for (const key of product.columns) {
      if (!variant || selected?.intent(key) === 'required') columns.add(key)
    }
    if (variant && selected) {
      for (const [key, domain] of values) domain.add(variant[key])
    } else if (product.defaults.size) {
      for (const axis of product.axes) values.set(axis.key, axis.values)
    } else {
      for (const row of matrix.product?.overrides ?? []) {
        if (!Object.values(row.cells).some((cell) => cell.intent === 'required')) continue
        for (const [key, domain] of values) domain.add(row.config[key])
      }
    }
  }
  for (const row of matrix.variants) {
    if (variant && !matrix.dimensions.every((d) => row.config[d] === variant[d])) continue
    const required = Object.keys(row.cells).filter((column) => row.cells[column] === 'required')
    if (!required.length) continue
    ticked++
    for (const column of required) columns.add(column)
    for (const [key, domain] of values) domain.add(row.config[key])
  }
  const dimensions = matrix.dimensions.flatMap((key) => {
    const item = definition.dimensions.find((d) => d.key === key)
    return item ? [{ ...item, values: item.values.filter((v) => values.get(key)?.has(v)) }] : []
  })
  const behaviors = definition.behaviors.filter((b) => {
    const expected = selected?.expected('action:' + b.action)
    return (
      (columns.has('behavior:' + b.key) || columns.has('action:' + b.action)) &&
      (!variant || matchesFilters(b.when, variant)) &&
      (!expected || matchesExpectation(expected, b.key))
    )
  })
  const keys = new Set(behaviors.map((b) => b.key))
  const cases = enabled.filter(
    (c) =>
      (!variant || matchesCase(c, variant)) &&
      c.steps.some((step) => step.behaviors.some((key) => keys.has(key))),
  )
  const pins = values.get('host')
  return {
    dimensions,
    behaviors,
    cases,
    ticked,
    hosts: pins ? hosts.filter((h) => pins.has(h.key)) : hosts,
  }
}

function Filters({
  draft,
  definition,
  variant,
  invalid,
  change,
}: {
  draft: LaunchScope
  definition: Definition
  variant?: Labels
  invalid: string
  change: (update: Partial<LaunchScope>) => void
}) {
  const campaigns = definition.campaigns.filter((c) => !c.retired)
  const matrix = definition.matrices?.find((m) => m.key === draft.matrix)
  const { cases, behaviors, dimensions, hosts, ticked } = useMemo(
    () => choices(definition, matrix, variant),
    [definition, matrix, variant],
  )
  const pinned = variant?.host !== undefined
  const selectedCampaign = campaigns.find((c) => c.key === draft.campaign)
  const defaultPolicy = selectedCampaign?.policy ?? 'exhaustive'
  const policy = effectivePolicy(draft, definition)
  const selectedCases = definition.cases.filter((c) => draft.cases.includes(c.key))
  const caseLabel =
    selectedCases.length === 1
      ? selectedCases[0].name || selectedCases[0].key
      : `${selectedCases.length} cases`
  const total =
    draft.cases.length + draft.behaviors.length + (variant ? 0 : Object.keys(draft.when).length)
  return (
    <>
      {matrix && (
        <div className="launch-matrix">
          <div className="toolbar">
            <strong>{matrix.name || matrix.key}</strong>
            <span className="small-text muted">
              {variant
                ? 'One saved row'
                : matrix.product
                  ? 'Ticked combinations'
                  : ticked.toLocaleString() +
                    ' of ' +
                    matrix.variants.length.toLocaleString() +
                    ' rows ticked'}
            </span>
          </div>
          {variant && dimensions.length > 0 && (
            <dl>
              {dimensions.map(({ key, name }) => (
                <div key={key}>
                  <dt className="small-text muted">{name || key}</dt>
                  <dd>{variant[key]}</dd>
                </div>
              ))}
            </dl>
          )}
        </div>
      )}
      <div className="launch-selectors">
        <Field label="Campaign">
          <select value={draft.campaign} onChange={(e) => change({ campaign: e.target.value })}>
            <option value="">{draft.matrix ? 'No campaign filter' : 'Entire Target'}</option>
            {campaigns.map((c) => (
              <option key={c.key} value={c.key}>
                {c.name || c.key}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Test Host">
          <select
            disabled={pinned}
            value={draft.host}
            onChange={(e) => change({ host: e.target.value })}
          >
            {!pinned && <option value="">Any eligible Host</option>}
            {draft.host && !hosts.some((h) => h.key === draft.host) && (
              <option value={draft.host}>{draft.host} · Unavailable</option>
            )}
            {hosts.map((h) => (
              <option key={h.key} value={h.key}>
                {h.name || h.key}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Coverage">
          <select
            value={draft.policy ?? ''}
            onChange={(e) => change({ policy: (e.target.value || null) as Coverage | null })}
          >
            <option value="">
              {selectedCampaign ? 'Campaign' : draft.matrix ? 'Matrix' : 'Target'} ·{' '}
              {policyNames[defaultPolicy]}
            </option>
            {policies.map((p) => (
              <option key={p} value={p}>
                {policyNames[p]}
              </option>
            ))}
          </select>
        </Field>
      </div>
      {invalid ? (
        <Notice tone="danger">{invalid}</Notice>
      ) : (
        <p className="small-text muted">{policyHints[policy]}</p>
      )}
      <details className="launch-filters inventory-form">
        <summary>
          Cases and filters
          {total > 0 && (
            <span className="muted"> · {draft.cases.length ? caseLabel : `${total} selected`}</span>
          )}
          {draft.slice && <span> · {invalid ? 'Check slice' : sliceLabel(draft.slice)}</span>}
        </summary>
        <div className="stack">
          {!variant && (
            <SliceFields
              slice={draft.slice}
              pairwise={policy === 'pairwise'}
              change={(slice) => change({ slice })}
            />
          )}
          <p className="muted small-text">
            {variant
              ? 'Filters can narrow the assertions for this configuration.'
              : matrix?.product
                ? 'The preview resolves supported combinations and per-cell exceptions.'
                : matrix
                  ? 'Only values from ticked rows in this matrix are shown.'
                  : 'These filters narrow this run. The saved Campaign stays unchanged.'}
          </p>
          <div className="inventory-fields">
            <Filter
              label="Cases"
              items={cases}
              selected={draft.cases}
              onChange={(cases) => change({ cases })}
              all="All matching cases"
              empty="No enabled cases"
            />
            <Filter
              label="Expected behaviors"
              items={behaviors}
              selected={draft.behaviors}
              onChange={(behaviors) => change({ behaviors })}
              all="All matching expected behaviors"
              empty="No expected behaviors"
            />
            {!variant &&
              dimensions.map((d) => (
                <Filter
                  key={d.key}
                  label={d.name || d.key}
                  items={d.values.map((value) => ({ key: value, name: value }))}
                  selected={Object.hasOwn(draft.when, d.key) ? (draft.when[d.key] ?? []) : []}
                  all="All matching values"
                  empty="No values"
                  onChange={(values) => {
                    const when = { ...draft.when, [d.key]: values }
                    if (!values.length) delete when[d.key]
                    change({ when })
                  }}
                />
              ))}
            <Field label="Selection seed">
              <input
                type="number"
                min={0}
                max={maxNumber}
                value={draft.seed}
                onChange={(e) => change({ seed: Number(e.target.value) })}
              />
            </Field>
          </div>
        </div>
      </details>
    </>
  )
}

type Preview = { scope: LaunchScope; plan?: Plan; error?: string }

export function LaunchDialog({
  selection,
  onClose,
}: {
  selection: Selection
  onClose: () => void
}) {
  const { api, snapshot, target, canWrite, refresh, navigate, notice } = useWorkspace()
  const pending = useMatrixDrafts(target.id).latest
  const [draft, setDraft] = useState(() => initialScope(selection))
  const [exact] = useState(() => selection.variant !== undefined)
  const [preview, setPreview] = useState<Preview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [removedSlice, setRemovedSlice] = useState(false)
  const current = preview?.scope === draft ? preview : undefined
  const plan = current?.plan
  const variant = selection.variant
  const invalid =
    draft.matrix !== selection.matrix_id || exact !== (variant !== undefined)
      ? 'The matrix selection changed. Reopen the saved matrix.'
      : invalidScope(draft, snapshot.definition, variant)
  const changed = plan && (plan.revision !== target.revision || plan.target_id !== target.id)
  const allowed =
    canWrite &&
    !invalid &&
    !changed &&
    plan &&
    plan.assignments.length > 0 &&
    !plan.truncated &&
    plan.digest

  function change(update: Partial<LaunchScope>) {
    setError('')
    if (Object.hasOwn(update, 'slice')) setRemovedSlice(!update.slice)
    setDraft((value) => {
      const next = { ...value, ...update }
      if (!next.slice) delete next.slice
      return next
    })
  }

  useEffect(() => {
    if (invalid) return
    const request = new AbortController()
    const timer = window.setTimeout(() => {
      api
        .preview(draft, request.signal)
        .then((value) => {
          if (!request.signal.aborted)
            setPreview({ scope: draft, plan: verifyPreview(draft, value, variant) })
        })
        .catch((reason) => {
          if (!request.signal.aborted) setPreview({ scope: draft, error: errorMessage(reason) })
        })
    }, 160)
    return () => {
      clearTimeout(timer)
      request.abort()
    }
  }, [api, draft, attempt, invalid, variant])

  const reload = async () => {
    setError('')
    setPreview(undefined)
    await refresh()
    setAttempt((value) => value + 1)
  }

  const start = async () => {
    if (!plan || !allowed || busy) return
    setBusy(true)
    setError('')
    try {
      const run = await api.start({ scope: plan.scope, digest: plan.digest })
      onClose()
      notice('Run accepted')
      navigate('runs', run.id)
      void refresh()
    } catch (reason) {
      setError(errorMessage(reason))
      setBusy(false)
      void refresh()
    }
  }

  return (
    <Dialog
      wide
      title="Start run"
      description={
        <span>
          {target.name} · {target.source || 'No source set'} ·{' '}
          {target.source_revision || 'Unpinned revision'}
        </span>
      }
      onClose={onClose}
      busy={busy}
      footer={
        <>
          {(error || current?.error || changed) && (
            <Button icon={RefreshCw} onClick={() => void reload()} disabled={busy}>
              Refresh plan
            </Button>
          )}
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="primary"
            icon={Play}
            busy={busy}
            disabled={!allowed}
            onClick={() => void start()}
          >
            {draft.slice
              ? invalid
                ? 'Start slice'
                : `Start slice ${draft.slice.number}`
              : removedSlice
                ? 'Start all matching rows'
                : 'Start run'}
          </Button>
        </>
      }
    >
      <div className="stack">
        {pending && (
          <Notice tone="warning">
            This run uses saved revision {target.revision}. Unsaved Spec Matrix changes are
            excluded.
          </Notice>
        )}
        <fieldset className="launch-scope stack" disabled={busy}>
          <Filters
            draft={draft}
            definition={snapshot.definition}
            variant={variant}
            invalid={invalid}
            change={change}
          />
        </fieldset>
        {!canWrite && (
          <Notice tone="warning">
            Starting a run requires a connected, active Target and operator access.
          </Notice>
        )}
        {invalid ? null : !current ? (
          <div role="status" className="row muted">
            <LoaderCircle size={16} aria-hidden className="spin" />
            Preparing plan…
          </div>
        ) : current.error ? (
          <Notice tone="danger">{current.error}</Notice>
        ) : changed ? (
          <Notice tone="warning">
            This Target changed. Refresh the plan to review the new revision.
          </Notice>
        ) : (
          plan && (
            <PlanPreview
              key={plan.digest}
              plan={plan}
              onPreviewSlice={
                variant ? undefined : () => change({ slice: { number: 1, rows: 64 } })
              }
            />
          )
        )}
        {error && <Notice tone="danger">{error}</Notice>}
      </div>
    </Dialog>
  )
}
