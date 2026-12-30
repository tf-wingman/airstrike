import { useState } from 'react'
import { Pencil, Play, Plus, Radio, Trash2 } from 'lucide-react'
import type { Binding, Host, ProbeResult, Resource } from '../../generated'
import {
  Button,
  Dialog,
  Drawer,
  Notice,
  Status,
  errorMessage,
  humanize,
  shortId,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from '../agents/AskInChat'
import { capacity, claiming, onHost, type Activity, type Placement } from './activity'
import { HostEditor, ResourceEditor } from './inventory-editors'
import { attached, noun, profileConflict, references, remove } from './records'
import { count, RunHistory, useAccessReasons, usePage } from './shared'

type Probe = { revision: number; pending?: boolean; result?: ProbeResult; error?: string }

export function useProbes() {
  const { api, revision } = useWorkspace()
  const [reports, setReports] = useState<Map<string, Probe>>(() => new Map())
  function report(key: string) {
    const value = reports.get(key)
    return value?.revision === revision ? value : undefined
  }
  async function probe(host: string) {
    if (report(host)?.pending) return
    const pending = { revision, pending: true }
    setReports((old) => new Map(old).set(host, pending))
    const update = (value: Probe) =>
      setReports((old) => (old.get(host) === pending ? new Map(old).set(host, value) : old))
    try {
      const result = await api.probe({ host })
      if (result.host !== host) throw new Error('The probe returned a different host.')
      update({ revision, result })
    } catch (err) {
      update({ revision, error: errorMessage(err) })
    }
  }
  return { report, probe }
}

type Probes = ReturnType<typeof useProbes>

export function roles(host: Host) {
  return [host.build && 'Build', host.test && 'Test'].filter(Boolean).join(' · ') || 'No role'
}

export function launchReason(host: Host, operatorReason?: string) {
  if (operatorReason) return operatorReason
  if (!host.test) return 'This host has no test role.'
  return host.disabled ? 'Enable this host first.' : ''
}

function unavailable(host: Host, profiles: Binding[]) {
  if (host.disabled) return 'Disabled'
  if (!host.binding) return 'Unbound'
  const profile = profiles.find((b) => b.key === host.binding)
  if (!profile?.enabled) return 'Profile unavailable'
  if (profileConflict(host, profile)) return 'Profile mismatch'
  return ''
}

export function Health({
  host,
  probes,
  activity,
}: {
  host: Host
  probes: Probes
  activity: Activity
}) {
  const { bindings } = useWorkspace()
  const report = probes.report(host.key)
  if (onHost(activity.entries, host.key).some((p) => p.quarantine !== undefined))
    return <Status status="quarantined" />
  const reason = unavailable(host, bindings)
  if (reason) return <Status status={host.disabled ? 'disabled' : 'blocked'} label={reason} />
  if (report?.pending) return <Status status="running" label="Probing" />
  if (report?.error || report?.result)
    return report.result?.available ? (
      <Status status="available" label="Probe passed" />
    ) : (
      <Status status="unavailable" label="Probe failed" />
    )
  return <Status status="idle" label="Not probed" />
}

export function Capacity({ item, activity }: { item: Host | Resource; activity: Activity }) {
  const { bindings } = useWorkspace()
  const host = 'transport' in item
  const reason = host ? unavailable(item, bindings) : item.disabled ? 'Disabled' : ''
  const total = host ? item.parallelism || 1 : item.capacity
  const units = host ? count(total, 'slot') : (total + ' ' + item.unit).trim()
  const entries = host ? onHost(activity.entries, item.key) : claiming(activity.entries, item.key)
  const { used, free, exclusive, quarantined } = capacity(
    entries,
    total,
    host ? undefined : item.key,
  )
  return (
    <span>
      {units}
      <span className="inventory-caption">
        {activity.error ? (
          'Reservations unavailable'
        ) : activity.loading ? (
          'Checking reservations…'
        ) : (
          <>
            {used} reserved ·{' '}
            {quarantined ? 'Quarantined' : reason || (exclusive ? 'Exclusive' : free + ' free')}
          </>
        )}
      </span>
    </span>
  )
}

function Connection({ host, binding, probes }: { host: Host; binding?: Binding; probes: Probes }) {
  const { operatorReason } = useAccessReasons()
  const status = probes.report(host.key)
  const observed = status?.result
  const reason = operatorReason
    ? operatorReason
    : host.disabled
      ? 'Enable this host before probing.'
      : !binding?.enabled
        ? 'Bind an enabled execution profile to probe this host.'
        : profileConflict(host, binding)
  return (
    <section>
      <div className="spread">
        <h3>Connection</h3>
        <Button
          small
          icon={Radio}
          disabled={!!reason}
          title={reason || undefined}
          busy={status?.pending}
          onClick={() => probes.probe(host.key)}
        >
          Probe host
        </Button>
      </div>
      <dl className="inventory-facts">
        <dt>Transport</dt>
        <dd>{host.transport === 'ssh' ? 'SSH' : 'Local to the execution service'}</dd>
        <dt>Profile</dt>
        <dd>{binding?.name || host.binding || 'Unbound'}</dd>
        {binding && (
          <>
            <dt>Commands</dt>
            <dd>
              <code>{binding.commands.join(', ') || 'None'}</code>
            </dd>
            <dt>Origins</dt>
            <dd>
              <code>{binding.origins.join(', ') || 'None'}</code>
            </dd>
            <dt>Browser</dt>
            <dd>{binding.browser ? 'Enabled' : 'Unavailable'}</dd>
            <dt>Sandbox</dt>
            <dd>{binding.sandbox ? 'Enabled' : 'Unavailable'}</dd>
          </>
        )}
      </dl>
      {reason && <span className="muted small-text">{reason}</span>}
      {status?.error && <Notice tone="danger">{status.error}</Notice>}
      {observed && (
        <Notice tone={observed.available ? 'success' : 'warning'}>
          <p>{observed.message}</p>
          <span className="small-text">
            {[observed.platform, observed.architecture, timestamp(observed.observed_at)]
              .filter(Boolean)
              .join(' · ')}
          </span>
        </Notice>
      )}
    </section>
  )
}

function Jobs({ entries, activity }: { entries: Placement[]; activity: Activity }) {
  const { navigate } = useWorkspace()
  const page = usePage(entries, 'Jobs', 15)
  return (
    <section>
      <h3>Current jobs</h3>
      {activity.error ? (
        <Notice tone="warning">{activity.error}</Notice>
      ) : activity.loading ? (
        <span role="status">Checking jobs…</span>
      ) : (
        !entries.length && <p className="muted">No active jobs or quarantines.</p>
      )}
      {page.visible.map(({ run, job, pinned, scenario, quarantine }) => (
        <div className="inventory-line" key={job.id}>
          <div>
            <button className="inventory-link" onClick={() => navigate('runs', run, job.id)}>
              {scenario.name || scenario.key} · <code>{shortId(job.id)}</code>
            </button>
            {pinned && (
              <span className="inventory-caption">Pinned to {pinned} · Awaiting placement</span>
            )}
            {job.reason && <p className="inventory-caption">{job.reason}</p>}
          </div>
          <Status status={job.status} />
          {quarantine !== undefined && (
            <Button
              small
              variant="danger"
              onClick={() => navigate('incidents', quarantine || undefined)}
            >
              Review quarantine
            </Button>
          )}
        </div>
      ))}
      {page.controls}
    </section>
  )
}

function HostInfo({ host, activity, probes }: { host: Host; activity: Activity; probes: Probes }) {
  const {
    snapshot: { definition },
    bindings,
    runs,
    navigate,
  } = useWorkspace()
  const { ownerReason } = useAccessReasons()
  const entries = onHost(activity.entries, host.key)
  const resources = definition.resources.filter((item) => attached(item, host))
  const page = usePage(resources, 'Resources', 20)
  const history = runs.filter((run) => run.hosts.includes(host.key) || run.scope.host === host.key)
  return (
    <>
      <dl className="inventory-facts">
        <dt>State</dt>
        <dd>
          <Health host={host} probes={probes} activity={activity} />
        </dd>
        <dt>Origin</dt>
        <dd>{humanize(host.origin ?? 'manual')}</dd>
        <dt>Platform</dt>
        <dd>{[host.platform, host.architecture].filter(Boolean).join(' · ') || 'Unspecified'}</dd>
        <dt>Roles</dt>
        <dd>{roles(host)}</dd>
        <dt>Parallelism</dt>
        <dd>
          <Capacity item={host} activity={activity} />
        </dd>
        {Object.keys(host.labels).length > 0 && (
          <>
            <dt>Capabilities</dt>
            <dd>
              <code>
                {Object.entries(host.labels)
                  .map(([k, v]) => k + '=' + v)
                  .join(' · ')}
              </code>
            </dd>
          </>
        )}
      </dl>
      <Connection
        host={host}
        binding={bindings.find((b) => b.key === host.binding)}
        probes={probes}
      />
      <Jobs entries={entries} activity={activity} />
      <section>
        <div className="spread">
          <h3>Resources</h3>
          <Button
            small
            icon={Plus}
            onClick={() => navigate('hosts', host.key, '~add')}
            disabled={!!ownerReason}
            title={ownerReason}
          >
            Add resource
          </Button>
        </div>
        {!resources.length && !Object.keys(host.capacity).length && (
          <span className="muted">No resources declared.</span>
        )}
        {Object.entries(host.capacity).map(([key, total]) => {
          const { used, free } = capacity(claiming(entries, key, host.key), total, key)
          const shared = definition.resources.find((r) => r.key === key)
          return (
            <div className="inventory-line" key={'local/' + key}>
              <span>
                {key}
                <span className="inventory-caption">Local capacity</span>
              </span>
              <span>
                {total}
                {shared ? (
                  <span className="inventory-caption">
                    <button
                      className="inventory-link"
                      onClick={() => navigate('hosts', '~resource', key)}
                    >
                      {shared.name || shared.key} takes precedence
                    </button>
                  </span>
                ) : (
                  !activity.loading &&
                  !activity.error && (
                    <span className="inventory-caption">
                      {used} reserved · {free} free
                    </span>
                  )
                )}
              </span>
            </div>
          )
        })}
        {page.visible.map((item) => (
          <div className="inventory-line" key={item.key}>
            <button
              className="inventory-link"
              onClick={() => navigate('hosts', '~resource', item.key)}
            >
              {item.name || item.key}
              {item.kind && <span className="inventory-caption">{item.kind}</span>}
            </button>
            <Capacity item={item} activity={activity} />
          </div>
        ))}
        {page.controls}
      </section>
      <RunHistory runs={history} host={host.key} />
    </>
  )
}

function ResourceInfo({ item, activity }: { item: Resource; activity: Activity }) {
  const {
    snapshot: { definition },
    navigate,
  } = useWorkspace()
  const hosts = definition.hosts.filter((h) => attached(item, h))
  const cases = definition.cases.filter((c) => Object.hasOwn(c.claims, item.key))
  const hostPage = usePage(hosts, 'Hosts', 20)
  const casePage = usePage(cases, 'Cases', 20)
  return (
    <>
      <dl className="inventory-facts">
        <dt>State</dt>
        <dd>
          <Status status={item.disabled ? 'disabled' : 'enabled'} />
        </dd>
        <dt>Origin</dt>
        <dd>{humanize(item.origin ?? 'manual')}</dd>
        <dt>Kind</dt>
        <dd>{item.kind || 'Unspecified'}</dd>
        <dt>Total capacity</dt>
        <dd>
          <Capacity item={item} activity={activity} />
        </dd>
      </dl>
      <Jobs entries={claiming(activity.entries, item.key)} activity={activity} />
      <section>
        <h3>Attached hosts</h3>
        {!item.hosts.length && (
          <p className="muted">All current and future hosts share this capacity.</p>
        )}
        {hostPage.visible.map((h) => (
          <div key={h.key} className="inventory-line">
            <button className="inventory-link" onClick={() => navigate('hosts', h.key)}>
              {h.name || h.key}
            </button>
            <span className="muted">{roles(h)}</span>
          </div>
        ))}
        {hostPage.controls}
      </section>
      <section>
        <h3>Case requirements</h3>
        {!cases.length && <p className="muted">No cases request this resource.</p>}
        {casePage.visible.map((c) => (
          <div key={c.key} className="inventory-line">
            <button className="inventory-link" onClick={() => navigate('cases', c.key)}>
              {c.name || c.key}
            </button>
            <span>
              {c.claims[item.key]} {item.unit}
            </span>
          </div>
        ))}
        {casePage.controls}
      </section>
    </>
  )
}

function Removal({
  item,
  activity,
  back,
}: {
  item: Host | Resource
  activity: Activity
  back: () => void
}) {
  const { snapshot, revision, saveDefinition, navigate } = useWorkspace()
  const { ownerReason } = useAccessReasons()
  const [base] = useState({ definition: snapshot.definition, revision })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const links = references(base.definition, item)
  const entries =
    'transport' in item ? onHost(activity.entries, item.key) : claiming(activity.entries, item.key)
  const blocked =
    ownerReason ||
    activity.loading ||
    activity.error ||
    entries.length ||
    ('transport' in item && links.length) ||
    base.revision !== revision
  async function confirm() {
    if (blocked || busy) return
    const origin = location.hash
    setBusy(true)
    try {
      await saveDefinition(
        remove(base.definition, item),
        'Remove ' + noun(item) + ' ' + item.key,
        base.revision,
      )
      // Refreshing a removed record can unmount this dialog before the ACK.
      if (location.hash === origin) navigate('hosts')
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog
      title={'Remove ' + (item.name || item.key) + '?'}
      onClose={back}
      busy={busy}
      footer={
        <>
          <Button disabled={busy} onClick={back}>
            Cancel
          </Button>
          <Button variant="danger" disabled={!!blocked} busy={busy} onClick={confirm}>
            Remove {noun(item)}
          </Button>
        </>
      }
    >
      <div className="stack inventory-detail">
        <p>Removal changes future plans. Historical runs retain their own records.</p>
        {'transport' in item && item.binding && (
          <Notice tone="warning">
            Removing this host releases its profile. Disable it to retain its dedication.
          </Notice>
        )}
        {ownerReason && <Notice tone="warning">{ownerReason}</Notice>}
        {base.revision !== revision && (
          <Notice tone="warning">The target changed. Reopen the latest revision.</Notice>
        )}
        {links.length > 0 && (
          <Notice tone="warning">
            {'transport' in item
              ? 'Update these references first or disable this host.'
              : 'These cases keep their claims. They may use matching local capacity or become blocked.'}{' '}
            {links.join(', ')}
          </Notice>
        )}
        {entries.length > 0 && (
          <Notice tone="warning">
            Finish current work and resolve any quarantine before removal.
          </Notice>
        )}
        <Jobs entries={entries} activity={activity} />
        {error && <Notice tone="danger">{error}</Notice>}
      </div>
    </Dialog>
  )
}

export function Details({
  item,
  activity,
  probes,
}: {
  item: Host | Resource
  activity: Activity
  probes: Probes
}) {
  const { navigate, launch } = useWorkspace()
  const close = () => navigate('hosts')
  const { ownerReason, operatorReason } = useAccessReasons()
  const [mode, setMode] = useState<'inspect' | 'edit' | 'remove'>('inspect')
  const back = () => setMode('inspect')
  const host = 'transport' in item
  const reason = host ? launchReason(item, operatorReason) : ''
  if (mode === 'edit')
    return host ? (
      <HostEditor value={item} onClose={back} onSaved={back} />
    ) : (
      <ResourceEditor value={item} onClose={back} onSaved={back} />
    )
  if (mode === 'remove') return <Removal item={item} activity={activity} back={back} />
  return (
    <Drawer
      title={item.name || item.key}
      description={
        <>
          {host ? 'Host' : 'Resource'} · <code>{item.key}</code>
        </>
      }
      onClose={close}
      footer={
        <>
          <Button
            variant="quiet"
            icon={Trash2}
            disabled={!!ownerReason}
            title={ownerReason}
            onClick={() => setMode('remove')}
          >
            Remove
          </Button>
          <Button
            icon={Pencil}
            disabled={!!ownerReason}
            title={ownerReason}
            onClick={() => setMode('edit')}
          >
            Edit
          </Button>
          {host && (
            <Button
              icon={Play}
              variant="primary"
              disabled={!!reason}
              title={reason || undefined}
              onClick={() => launch({ host_id: item.key })}
            >
              Start run
            </Button>
          )}
        </>
      }
    >
      <div className="stack inventory-detail">
        {item.notes && <p>{item.notes}</p>}
        {reason && <Notice tone="info">{reason}</Notice>}
        {host ? (
          <HostInfo host={item} activity={activity} probes={probes} />
        ) : (
          <ResourceInfo item={item} activity={activity} />
        )}
        <AskInChat
          small
          focus={{
            page: 'hosts',
            kind: host ? 'host' : 'resource',
            key: item.key,
            enabled: !item.disabled,
          }}
          close={close}
        />
      </div>
    </Drawer>
  )
}
