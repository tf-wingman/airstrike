import { Fragment, useEffect, useMemo, useState } from 'react'
import { Copy, Layers, Pencil, Play, Plus } from 'lucide-react'
import type { Campaign, Plan, RunSummary } from '../../generated'
import { displayReason } from '../../terms'
import { HistoryControl } from '../../shell/HistoryControl'
import {
  Button,
  Drawer,
  Empty,
  Field,
  IconButton,
  Notice,
  PageHeader,
  Search,
  Status,
  errorMessage,
  humanize,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from '../agents/AskInChat'
import { Editor, Selection } from './editor'
import { duplicate, newCampaign, policyHints, policyNames, withFilter } from './records'
import {
  OriginLabel,
  RunHistory,
  RunLink,
  count,
  search,
  useAccessReasons,
  usePage,
} from './shared'

function CampaignEditor({ source, copy }: { source?: Campaign; copy: boolean }) {
  const {
    navigate,
    snapshot: { definition },
  } = useWorkspace()
  const initial =
    copy && source ? duplicate(source, definition.campaigns) : (source ?? newCampaign())
  return (
    <Editor
      initial={initial}
      creating={!source || copy}
      onClose={() => navigate('campaigns', source?.key)}
      onSaved={(value) => navigate('campaigns', value.key)}
    >
      {(item, patch, base) => (
        <>
          <Field label="Description">
            <textarea
              rows={2}
              value={item.description}
              onChange={(e) => patch({ description: e.target.value })}
            />
          </Field>
          <Field label="Coverage policy" hint={policyHints[item.policy]}>
            <select
              value={item.policy}
              onChange={(e) => patch({ policy: e.target.value as Campaign['policy'] })}
            >
              {Object.entries(policyNames).map(([key, label]) => (
                <option value={key} key={key}>
                  {label}
                </option>
              ))}
            </select>
          </Field>
          <hr />
          <div>
            <h3>Scope</h3>
            <p className="muted small-text">
              The filters apply together. Clear a filter to include every value, including future
              additions.
            </p>
          </div>
          <div className="inventory-fields">
            <Selection
              label="Cases"
              items={base.cases}
              selected={item.cases}
              all="All cases"
              empty="All cases added later"
              onChange={(cases) => patch({ cases })}
            />
            <Selection
              label="Expected behaviors"
              items={base.behaviors}
              selected={item.behaviors}
              all="All expected behaviors"
              empty="All expected behaviors added later"
              onChange={(behaviors) => patch({ behaviors })}
            />
            {base.dimensions.map((dimension) => (
              <Selection
                key={dimension.key}
                label={dimension.name || dimension.key}
                items={dimension.values.map((v) => ({ key: v, name: v }))}
                selected={Object.hasOwn(item.when, dimension.key) ? item.when[dimension.key] : []}
                all="All values"
                empty="No values yet"
                onChange={(values) => patch({ when: withFilter(item.when, dimension.key, values) })}
              />
            ))}
          </div>
          {source && !copy && (
            <label className="inventory-check">
              <input
                type="checkbox"
                checked={item.retired}
                onChange={(e) => patch({ retired: e.target.checked })}
              />
              Retire this campaign and keep its run history
            </label>
          )}
        </>
      )}
    </Editor>
  )
}

function filters(item: Campaign) {
  return (
    Object.entries(item.when)
      .map(([dimension, values]) => dimension + ' = ' + values.join(' or '))
      .join(' · ') || 'All configurations'
  )
}

function summarize(plan: Plan) {
  const assignments = new Map<string, number>()
  for (const job of plan.assignments) {
    assignments.set(job.case, (assignments.get(job.case) ?? 0) + 1)
  }
  const checks = new Map<string, number>()
  const omissions = new Map<string, number>()
  for (const item of plan.obligations) {
    checks.set(item.disposition, (checks.get(item.disposition) ?? 0) + 1)
    if (item.disposition !== 'selected') {
      const reason = [humanize(item.disposition), displayReason(item.reason)]
        .filter(Boolean)
        .join(' · ')
      omissions.set(reason, (omissions.get(reason) ?? 0) + 1)
    }
  }
  const blockers = new Set(plan.assignments.map((a) => a.blocked).filter(Boolean))
  const names = new Map(plan.definition.cases.map((c) => [c.key, c.name]))
  return { assignments: [...assignments], checks, blockers, names, omissions: [...omissions] }
}

function Summary({ plan }: { plan: Plan }) {
  const { navigate } = useWorkspace()
  const { assignments, checks, blockers, names, omissions } = useMemo(() => summarize(plan), [plan])
  const page = usePage(assignments, 'Cases', 20)
  const reasons = usePage(omissions, 'Reasons', 8)
  return (
    <>
      {plan.truncated && (
        <Notice tone="warning">
          Partial preview. Counts cover the returned rows. Open Start run to narrow the filters or
          preview one configuration slice. Pairwise coverage requires the full filtered grid.
        </Notice>
      )}
      {plan.warnings.length > 0 && <Notice tone="warning">{plan.warnings.join(' ')}</Notice>}
      <div className="muted">
        {count(assignments.length, 'case')} · {count(plan.assignments.length, 'job')}
        {checks.size > 0 && (
          <div className="small-text">
            Obligations · {[...checks].map(([key, n]) => humanize(key) + ' ' + n).join(' · ')}
          </div>
        )}
      </div>
      {omissions.length > 0 && (
        <details>
          <summary>
            {count(plan.obligations.length - (checks.get('selected') ?? 0), 'omitted combination')}
          </summary>
          {reasons.visible.map(([reason, total]) => (
            <p key={reason} className="inventory-caption">
              {total} · {reason}
            </p>
          ))}
          {reasons.controls}
        </details>
      )}
      {blockers.size > 0 && <Notice tone="warning">{[...blockers].join(' ')}</Notice>}
      {!plan.truncated && !assignments.length && (
        <p>No jobs match this selection. Check the host, filters and case mappings.</p>
      )}
      {page.visible.map(([key, jobs]) => (
        <div className="inventory-line" key={key}>
          <button className="inventory-link" onClick={() => navigate('cases', key)}>
            {names.get(key) || key}
          </button>
          <span className="muted">{count(jobs, 'job')}</span>
        </div>
      ))}
      {page.controls}
    </>
  )
}

function Matches({ campaign, host }: { campaign: string; host: string }) {
  const { api, target, revision } = useWorkspace()
  const [plan, setPlan] = useState<Plan>()
  const [error, setError] = useState('')
  useEffect(() => {
    const controller = new AbortController()
    const signal = controller.signal
    setError('')
    setPlan(undefined)
    api
      .preview(
        { campaign, host, cases: [], behaviors: [], when: {}, policy: null, seed: 0 },
        signal,
      )
      .then((value) => {
        if (signal.aborted) return
        if (value.target_id !== target.id) setError('The preview belongs to another target.')
        else if (value.revision !== revision)
          setError('The target changed. Refresh to see the new selection.')
        else setPlan(value)
      })
      .catch((err) => {
        if (!signal.aborted) setError(errorMessage(err))
      })
    return () => controller.abort()
  }, [api, target.id, revision, campaign, host])
  if (error) return <Notice tone="warning">{error}</Notice>
  return plan ? (
    <Summary plan={plan} />
  ) : (
    <span role="status" className="muted">
      Resolving selection…
    </span>
  )
}

function runReason(item: Campaign, operatorReason?: string) {
  if (item.retired) return 'Restore this campaign before starting a run.'
  return operatorReason
}

function CampaignDetail({ item }: { item: Campaign }) {
  const {
    navigate,
    launch,
    revision,
    runs,
    snapshot: { definition },
  } = useWorkspace()
  const close = () => navigate('campaigns')
  const { operatorReason } = useAccessReasons()
  const [pin, setPin] = useState('')
  const cases = usePage(item.cases, 'Saved cases', 12)
  const behaviors = usePage(item.behaviors, 'Saved expected behaviors', 12)
  const unavailable = pin && !definition.hosts.some((h) => h.key === pin && h.test && !h.disabled)
  const reason = unavailable ? 'Choose an available test host.' : runReason(item, operatorReason)
  const scope = runs.filter((r) => r.scope.campaign === item.key)
  return (
    <Drawer
      title={item.name || item.key}
      description={
        <>
          <code>{item.key}</code> · {item.retired ? 'Retired' : 'Campaign'}
        </>
      }
      onClose={close}
      footer={
        <>
          <Button
            icon={Copy}
            disabled={!!operatorReason}
            title={operatorReason}
            onClick={() => navigate('campaigns', item.key, '~copy')}
          >
            Duplicate
          </Button>
          <Button
            icon={Pencil}
            disabled={!!operatorReason}
            title={operatorReason}
            onClick={() => navigate('campaigns', item.key, '~edit')}
          >
            Edit
          </Button>
          <Button
            icon={Play}
            variant="primary"
            disabled={!!reason}
            title={reason || undefined}
            onClick={() => launch({ campaign_id: item.key, host_id: pin || undefined })}
          >
            Start run
          </Button>
        </>
      }
    >
      <div className="stack inventory-detail">
        {item.description && <p>{item.description}</p>}
        <dl className="inventory-facts">
          <dt>Origin</dt>
          <dd>{humanize(item.origin ?? 'manual')}</dd>
          <dt>Coverage</dt>
          <dd>
            {policyNames[item.policy]}
            <span className="inventory-caption">{policyHints[item.policy]}</span>
          </dd>
          <dt>Cases</dt>
          <dd>
            {item.cases.length
              ? cases.visible.map((key, i) => (
                  <Fragment key={key}>
                    {i > 0 && ', '}
                    <button className="inventory-link" onClick={() => navigate('cases', key)}>
                      {definition.cases.find((c) => c.key === key)?.name || key}
                    </button>
                  </Fragment>
                ))
              : 'All cases'}
            {cases.controls}
          </dd>
          <dt>Expected behaviors</dt>
          <dd>
            {behaviors.visible
              .map((key) => definition.behaviors.find((b) => b.key === key)?.name || key)
              .join(', ') || 'All expected behaviors'}
            {behaviors.controls}
          </dd>
          <dt>Filters</dt>
          <dd>{filters(item)}</dd>
        </dl>
        <AskInChat
          small
          focus={{ page: 'campaigns', kind: 'campaign', key: item.key, enabled: !item.retired }}
          close={close}
        />
        {reason && <Notice tone="warning">{reason}</Notice>}
        {!item.retired && (
          <section>
            <h3>Run selection</h3>
            <Field label="Test host" hint="Applies to this launch only.">
              <select value={pin} onChange={(e) => setPin(e.target.value)}>
                <option value="">Any eligible host</option>
                {unavailable && (
                  <option disabled value={pin}>
                    {pin} · Unavailable
                  </option>
                )}
                {definition.hosts
                  .filter((h) => h.test && !h.disabled)
                  .map((h) => (
                    <option value={h.key} key={h.key}>
                      {h.name || h.key}
                    </option>
                  ))}
              </select>
            </Field>
            {!unavailable && <Matches key={revision + '/' + pin} campaign={item.key} host={pin} />}
          </section>
        )}
        <RunHistory runs={scope} />
      </div>
    </Drawer>
  )
}

export function CampaignsPage() {
  const { target } = useWorkspace()
  return <Campaigns key={target.id} />
}

function Campaigns() {
  const {
    snapshot: { definition },
    navigate,
    launch,
    route,
    runs,
    hasOlderRuns,
  } = useWorkspace()
  const noRun = hasOlderRuns ? 'No recent run' : 'No runs'
  const latestByCampaign = useMemo(() => {
    const latest = new Map<string, RunSummary>()
    for (const run of runs) {
      const key = run.scope.campaign
      if (key && !latest.has(key)) latest.set(key, run)
    }
    return latest
  }, [runs])
  const { operatorReason } = useAccessReasons()
  const { campaigns } = definition
  const [query, setQuery] = useState('')
  const [state, setState] = useState('all')
  const shown = campaigns.filter(
    (c) =>
      (state === 'all' || c.retired === (state === 'retired')) &&
      search(
        query,
        c.key,
        c.name,
        c.description,
        c.origin ?? 'manual',
        policyNames[c.policy],
        filters(c),
        ...c.cases,
        ...c.behaviors,
      ),
  )
  const selected = campaigns.find((c) => c.key === route.id)
  const creating = route.id === '~new'
  const editing = route.sub === '~edit' || route.sub === '~copy'
  const page = usePage(shown, 'Campaigns', 40, state + '/' + query)

  return (
    <div className="inventory-view">
      <PageHeader
        title="Campaigns"
        description={
          count(campaigns.filter((c) => !c.retired).length, 'active campaign') +
          ' · ' +
          campaigns.filter((c) => c.retired).length +
          ' retired'
        }
        actions={
          <Button
            variant="primary"
            icon={Plus}
            disabled={!!operatorReason}
            title={operatorReason}
            onClick={() => navigate('campaigns', '~new')}
          >
            Add campaign
          </Button>
        }
      />
      {route.id && !creating && !selected && (
        <Notice tone="warning">This campaign is unavailable in this target.</Notice>
      )}
      {campaigns.length ? (
        <>
          <div className="toolbar">
            <Search
              label="Search campaigns"
              placeholder="Search campaigns…"
              value={query}
              onChange={setQuery}
            />
            <select
              aria-label="Campaign status"
              value={state}
              onChange={(e) => setState(e.target.value)}
            >
              <option value="all">All campaigns</option>
              <option value="active">Active</option>
              <option value="retired">Retired</option>
            </select>
            {!selected && !creating && <HistoryControl />}
          </div>
          {page.controls}
          {!shown.length ? (
            <Empty
              title="No matching campaigns"
              action={
                <Button
                  onClick={() => {
                    setState('all')
                    setQuery('')
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : (
            <div className="table-wrap inventory-adaptive">
              <table aria-label="Campaigns">
                <thead>
                  <tr>
                    <th>Campaign</th>
                    <th className="inventory-secondary">Scope</th>
                    <th className="inventory-secondary">Coverage</th>
                    <th className="inventory-secondary">Last run</th>
                    <th className="inventory-action-title">Run</th>
                  </tr>
                </thead>
                <tbody>
                  {page.visible.map((item) => {
                    const latest = latestByCampaign.get(item.key)
                    const reason = runReason(item, operatorReason)
                    const cases = item.cases.length ? count(item.cases.length, 'case') : 'All cases'
                    return (
                      <tr key={item.key}>
                        <th scope="row" className="inventory-name">
                          <button
                            className="inventory-link"
                            onClick={() => navigate('campaigns', item.key)}
                          >
                            {item.name || item.key}
                          </button>
                          <OriginLabel origin={item.origin} />
                          <span className="inventory-caption inventory-secondary">
                            {item.retired && 'Retired · '}
                            <code>{item.key}</code>
                          </span>
                          <span className="inventory-compact inventory-caption">
                            {cases} · {policyNames[item.policy]}
                          </span>
                          <span className="inventory-compact">
                            {item.retired ? (
                              <Status status="retired" />
                            ) : latest ? (
                              <Status
                                status={latest.status}
                                label={'Last run ' + humanize(latest.status).toLowerCase()}
                              />
                            ) : (
                              <Status status="idle" label={noRun} />
                            )}
                          </span>
                        </th>
                        <td className="inventory-name inventory-secondary">
                          {cases}
                          {' · '}
                          {item.behaviors.length
                            ? count(item.behaviors.length, 'expected behavior')
                            : 'All expected behaviors'}
                          <span className="inventory-caption">{filters(item)}</span>
                        </td>
                        <td className="inventory-secondary">{policyNames[item.policy]}</td>
                        <td className="inventory-secondary">
                          {latest ? (
                            <>
                              <RunLink run={latest} />
                              <span className="inventory-caption">
                                <Status status={latest.status} />
                              </span>
                            </>
                          ) : (
                            <span className="muted">{noRun}</span>
                          )}
                        </td>
                        <td>
                          <div className="row inventory-row-actions">
                            <IconButton
                              small
                              icon={Copy}
                              className="inventory-secondary"
                              label={'Duplicate ' + (item.name || item.key)}
                              disabled={!!operatorReason}
                              title={operatorReason ?? 'Duplicate campaign'}
                              onClick={() => navigate('campaigns', item.key, '~copy')}
                            />
                            <Button
                              small
                              icon={Play}
                              aria-label={'Start run for ' + (item.name || item.key)}
                              disabled={!!reason}
                              title={reason || undefined}
                              onClick={() => launch({ campaign_id: item.key })}
                            >
                              Start run
                            </Button>
                          </div>
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            </div>
          )}
        </>
      ) : (
        <Empty
          icon={Layers}
          title="No campaigns yet"
          description={
            !operatorReason
              ? 'Save a set of cases, expected behaviors and configurations to reuse across runs.'
              : 'An operator can add a saved selection for this target.'
          }
        />
      )}
      {creating || (selected && editing) ? (
        <CampaignEditor
          key={route.id + '/' + route.sub}
          source={selected}
          copy={route.sub === '~copy'}
        />
      ) : (
        selected && <CampaignDetail key={selected.key} item={selected} />
      )}
    </div>
  )
}
