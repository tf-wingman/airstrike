import { useEffect, useState } from 'react'
import { LoaderCircle, Play, RefreshCw } from 'lucide-react'
import type { Coverage, Definition, LaunchScope, Plan } from '../../generated'
import { Button, Dialog, Field, Notice, errorMessage } from '../../ui'
import { useMatrixDrafts } from '../matrix/drafts'
import { useWorkspace, type Selection } from '../../workspace'
import { sliceLabel } from '../execution/summary'
import { Selection as Filter } from '../resources/editor'
import { policyHints, policyNames } from '../resources/records'
import { PlanPreview } from './plan'
import { SliceFields } from './SliceFields'
import { effectivePolicy, invalidScope, maxNumber, verifyPreview } from './scope'
import './launch.css'

const policies = Object.keys(policyNames) as Coverage[]

function initialScope(selection: Selection): LaunchScope {
  return {
    campaign: selection.campaign_id ?? '',
    host: selection.host_id ?? '',
    cases: selection.case_id ? [selection.case_id] : [],
    behaviors: [],
    when: {},
    policy: null,
    seed: 0,
  }
}

function Filters({
  draft,
  definition,
  invalid,
  change,
}: {
  draft: LaunchScope
  definition: Definition
  invalid: string
  change: (update: Partial<LaunchScope>) => void
}) {
  const campaigns = definition.campaigns.filter((c) => !c.retired)
  const testHosts = definition.hosts.filter((h) => h.test && !h.disabled)
  const selectedCampaign = campaigns.find((c) => c.key === draft.campaign)
  const defaultPolicy = selectedCampaign?.policy ?? 'exhaustive'
  const policy = effectivePolicy(draft, definition)
  const selectedCases = definition.cases.filter((c) => draft.cases.includes(c.key))
  const caseLabel =
    selectedCases.length === 1
      ? selectedCases[0].name || selectedCases[0].key
      : `${selectedCases.length} cases`
  const total = draft.cases.length + draft.behaviors.length + Object.keys(draft.when).length
  return (
    <>
      <div className="launch-selectors">
        <Field label="Campaign">
          <select value={draft.campaign} onChange={(e) => change({ campaign: e.target.value })}>
            <option value="">Entire Target</option>
            {campaigns.map((c) => (
              <option key={c.key} value={c.key}>
                {c.name || c.key}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Test Host">
          <select value={draft.host} onChange={(e) => change({ host: e.target.value })}>
            <option value="">Any eligible Host</option>
            {testHosts.map((h) => (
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
              {selectedCampaign ? 'Campaign' : 'Target'} · {policyNames[defaultPolicy]}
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
          <SliceFields
            slice={draft.slice}
            pairwise={policy === 'pairwise'}
            change={(slice) => change({ slice })}
          />
          <p className="muted small-text">
            These filters narrow this run. The saved Campaign stays unchanged.
          </p>
          <div className="inventory-fields">
            <Filter
              label="Cases"
              items={definition.cases.filter((c) => !c.disabled)}
              selected={draft.cases}
              onChange={(cases) => change({ cases })}
              all="All matching cases"
              empty="No enabled cases"
            />
            <Filter
              label="Behaviors"
              items={definition.behaviors}
              selected={draft.behaviors}
              onChange={(behaviors) => change({ behaviors })}
              all="All matching behaviors"
              empty="No behaviors"
            />
            {definition.dimensions.map((d) => (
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
  const [preview, setPreview] = useState<Preview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [removedSlice, setRemovedSlice] = useState(false)
  const current = preview?.scope === draft ? preview : undefined
  const plan = current?.plan
  const invalid = invalidScope(draft, snapshot.definition)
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
            setPreview({ scope: draft, plan: verifyPreview(draft, value) })
        })
        .catch((reason) => {
          if (!request.signal.aborted) setPreview({ scope: draft, error: errorMessage(reason) })
        })
    }, 160)
    return () => {
      clearTimeout(timer)
      request.abort()
    }
  }, [api, draft, attempt, invalid])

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
              onPreviewSlice={() => change({ slice: { number: 1, rows: 64 } })}
            />
          )
        )}
        {error && <Notice tone="danger">{error}</Notice>}
      </div>
    </Dialog>
  )
}
