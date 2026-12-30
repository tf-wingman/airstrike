import { Fragment, useState } from 'react'
import {
  Check,
  ChevronRight,
  CornerDownRight,
  Grid3X3,
  List,
  Network,
  Play,
  Plus,
  Server,
} from 'lucide-react'
import type { Host, Resource } from '../../generated'
import { pages } from '../../routes'
import { Button, Empty, IconButton, Notice, PageHeader, Search, Status } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useActivity, type Activity } from './activity'
import { Capacity, Details, Health, launchReason, roles, useProbes } from './details'
import { HostEditor, ResourceEditor } from './inventory-editors'
import { attached, toggle } from './records'
import { count, OriginLabel, search, useAccessReasons, usePage } from './shared'
import './hosts.css'

type Probes = ReturnType<typeof useProbes>

function ResourceLink({ item }: { item: Resource }) {
  const { navigate } = useWorkspace()
  return (
    <div className="inventory-name">
      <button className="inventory-link" onClick={() => navigate('hosts', '~resource', item.key)}>
        {item.name || item.key}
      </button>
      <OriginLabel origin={item.origin} />
      {item.name && <code className="inventory-caption">{item.key}</code>}
      <span className="inventory-compact inventory-caption">
        {item.kind || 'Resource'} · {item.disabled ? 'Disabled' : 'Enabled'}
      </span>
    </div>
  )
}

function HostTree({
  query,
  activity,
  probes,
}: {
  query: string
  activity: Activity
  probes: Probes
}) {
  const {
    snapshot: {
      definition: { hosts, resources },
    },
    navigate,
    launch,
  } = useWorkspace()
  const { operatorReason } = useAccessReasons()
  const [expanded, setExpanded] = useState<string[]>([])
  const shared = new Set(resources.map((r) => r.key))
  const matching = query
    ? resources.filter((r) => search(query, r.name, r.key, r.kind, r.origin ?? 'manual'))
    : []
  const globalMatch = matching.some((r) => r.hosts.length === 0)
  const localMatches = new Set(matching.flatMap((r) => r.hosts))
  const matches = hosts
    .map((host) => {
      const found = search(
        query,
        host.name,
        host.key,
        host.origin ?? 'manual',
        host.transport,
        host.platform,
        host.architecture,
        host.binding,
        roles(host),
        ...Object.keys(host.capacity),
        ...Object.keys(host.labels),
        ...Object.values(host.labels),
      )
      return { host, found }
    })
    .filter(({ host, found }) => found || globalMatch || localMatches.has(host.key))
  const page = usePage(matches, 'Hosts', 40, query)
  if (!matches.length)
    return (
      <Empty title="No matching hosts" description="Try a different host, platform or resource." />
    )
  return (
    <>
      {page.controls}
      <div className="table-wrap inventory-adaptive">
        <table aria-label="Host tree">
          <thead>
            <tr>
              <th>Host</th>
              <th className="inventory-secondary">Connection</th>
              <th className="inventory-secondary">Platform</th>
              <th className="inventory-secondary">Roles</th>
              <th className="inventory-secondary">Capacity</th>
              <th className="inventory-secondary">State</th>
              <th className="inventory-action-title">Run</th>
            </tr>
          </thead>
          <tbody>
            {page.visible.map(({ host, found }) => {
              const items = resources.filter((r) => attached(r, host))
              const shown = found ? items : matching.filter((r) => attached(r, host))
              const open = expanded.includes(host.key) || !found
              const reason = launchReason(host, operatorReason)
              const local = Object.entries(host.capacity).filter(([key]) => !shared.has(key))
              const label = [
                items.length && count(items.length, 'shared resource'),
                ...local.slice(0, 2).map(([k, v]) => k + ' ' + v),
                local.length > 2 && '+' + (local.length - 2),
              ]
                .filter(Boolean)
                .join(' · ')
              const transport = host.transport === 'ssh' ? 'SSH' : 'Local'
              return (
                <Fragment key={host.key}>
                  <tr>
                    <th scope="row">
                      <div className="row">
                        {shown.length && found ? (
                          <IconButton
                            small
                            icon={ChevronRight}
                            className="inventory-toggle"
                            label={
                              (open ? 'Collapse ' : 'Expand ') +
                              (host.name || host.key) +
                              ' resources'
                            }
                            aria-expanded={open}
                            onClick={() => setExpanded(toggle(expanded, host.key))}
                          />
                        ) : (
                          <Server aria-hidden size={16} className="inventory-server muted" />
                        )}
                        <div className="inventory-name">
                          <button
                            className="inventory-link"
                            onClick={() => navigate('hosts', host.key)}
                          >
                            {host.name || host.key}
                          </button>
                          <OriginLabel origin={host.origin} />
                          <span className="inventory-caption inventory-secondary">
                            {label || (host.name && host.key)}
                          </span>
                          <span className="inventory-compact inventory-caption">
                            {[transport, host.platform, roles(host)].filter(Boolean).join(' · ')}
                          </span>
                          <span className="inventory-compact">
                            <Health host={host} probes={probes} activity={activity} />
                          </span>
                        </div>
                      </div>
                    </th>
                    <td className="inventory-secondary">
                      {transport}
                      <code className="inventory-caption">{host.binding || 'No profile'}</code>
                    </td>
                    <td className="inventory-secondary">
                      {host.platform || '—'}
                      <span className="inventory-caption mono">{host.architecture}</span>
                    </td>
                    <td className="inventory-secondary">{roles(host)}</td>
                    <td className="inventory-secondary">
                      <Capacity item={host} activity={activity} />
                    </td>
                    <td className="inventory-secondary">
                      <Health host={host} probes={probes} activity={activity} />
                    </td>
                    <td>
                      <div className="row inventory-row-actions">
                        <Button
                          small
                          icon={Play}
                          aria-label={'Start run on ' + (host.name || host.key)}
                          disabled={!!reason}
                          title={reason || undefined}
                          onClick={() => launch({ host_id: host.key })}
                        >
                          Start run
                        </Button>
                      </div>
                    </td>
                  </tr>
                  {open &&
                    shown.slice(0, 12).map((item) => (
                      <tr key={item.key} className="inventory-child">
                        <th scope="row">
                          <div className="row">
                            <CornerDownRight aria-hidden size={15} className="muted" />
                            <ResourceLink item={item} />
                          </div>
                        </th>
                        <td colSpan={3} className="inventory-secondary">
                          {item.kind || 'Resource'} ·{' '}
                          {item.hosts.length ? count(item.hosts.length, 'host') : 'All hosts'}
                        </td>
                        <td>
                          <Capacity item={item} activity={activity} />
                        </td>
                        <td colSpan={2} className="inventory-secondary">
                          <Status status={item.disabled ? 'disabled' : 'enabled'} />
                        </td>
                      </tr>
                    ))}
                  {open && shown.length > 12 && (
                    <tr className="inventory-child">
                      <td colSpan={7}>
                        <Button variant="quiet" small onClick={() => navigate('hosts', host.key)}>
                          Showing 12 of {shown.length} · View all resources for{' '}
                          {host.name || host.key}
                        </Button>
                      </td>
                    </tr>
                  )}
                </Fragment>
              )
            })}
          </tbody>
        </table>
      </div>
    </>
  )
}

function ResourceTable({
  query,
  activity,
  matrix,
}: {
  query: string
  activity: Activity
  matrix: boolean
}) {
  const {
    snapshot: {
      definition: { hosts, resources },
    },
    navigate,
  } = useWorkspace()
  const matches = hosts.filter((h) => search(query, h.name, h.key))
  const matchedHosts = new Set(matches.map((h) => h.key))
  const local = matrix
    ? [
        ...new Set(
          hosts.flatMap((h) =>
            Object.keys(h.capacity).filter((k) => matchedHosts.has(h.key) || search(query, k)),
          ),
        ),
      ]
    : []
  const found = resources.filter(
    (r) =>
      search(query, r.key, r.name, r.kind, r.unit, r.origin ?? 'manual') ||
      (r.hosts.length ? r.hosts.some((k) => matchedHosts.has(k)) : matchedHosts.size > 0),
  )
  const page = usePage([...found, ...local], 'Resources', 40, query)
  // Keep all attachments visible, placing matching hosts on the first page.
  const ordered =
    query && matches.length ? [...matches, ...hosts.filter((h) => !matchedHosts.has(h.key))] : hosts
  const columns = usePage(ordered, 'Hosts', 12, query)
  const visibleResources = page.visible.filter((r) => typeof r !== 'string')
  const visibleLocal = page.visible.filter((r) => typeof r === 'string')
  if (!local.length && !found.length)
    return (
      <Empty
        title={query ? 'No matching resources' : 'No resources yet'}
        description={
          query
            ? 'Try another resource or host.'
            : 'Add a resource to declare shared capacity and attach it to hosts.'
        }
      />
    )
  return (
    <>
      {(page.controls || (matrix && columns.controls)) && (
        <div className="toolbar spread">
          {page.controls}
          {matrix && columns.controls}
        </div>
      )}
      <div className={'table-wrap' + (matrix ? ' inventory-matrix' : ' inventory-adaptive')}>
        <table aria-label={matrix ? 'Resource matrix' : 'Resources'}>
          <thead>
            <tr>
              <th>Resource</th>
              <th className="inventory-secondary">Kind</th>
              <th>Total capacity</th>
              {matrix ? (
                columns.visible.map((h) => (
                  <th key={h.key}>
                    <button className="inventory-link" onClick={() => navigate('hosts', h.key)}>
                      {h.name || h.key}
                    </button>
                  </th>
                ))
              ) : (
                <>
                  <th className="inventory-secondary">Attached hosts</th>
                  <th className="inventory-secondary">State</th>
                </>
              )}
            </tr>
          </thead>
          <tbody>
            {visibleResources.map((item) => (
              <tr key={item.key}>
                <th scope="row">
                  <ResourceLink item={item} />
                </th>
                <td className="inventory-secondary">{item.kind || '—'}</td>
                <td>
                  <Capacity item={item} activity={activity} />
                </td>
                {matrix ? (
                  columns.visible.map((h) => {
                    const linked = attached(item, h)
                    return (
                      <td key={h.key}>
                        <button
                          className="inventory-cell"
                          title={linked ? 'Attached' : 'Not attached'}
                          aria-label={
                            (item.name || item.key) +
                            ' on ' +
                            (h.name || h.key) +
                            (linked ? ', attached' : ', not attached')
                          }
                          onClick={() => navigate('hosts', '~resource', item.key)}
                        >
                          {linked ? <Check size={16} aria-hidden /> : '—'}
                        </button>
                      </td>
                    )
                  })
                ) : (
                  <>
                    <td className="inventory-secondary">
                      {item.hosts.length
                        ? item.hosts.slice(0, 3).map((key, i) => (
                            <Fragment key={key}>
                              {i > 0 && ', '}
                              <button
                                className="inventory-link"
                                onClick={() => navigate('hosts', key)}
                              >
                                {hosts.find((h) => h.key === key)?.name || key}
                              </button>
                            </Fragment>
                          ))
                        : 'All hosts'}
                      {item.hosts.length > 3 && (
                        <button
                          className="inventory-link"
                          onClick={() => navigate('hosts', '~resource', item.key)}
                        >
                          {' · '}
                          {item.hosts.length - 3} more
                        </button>
                      )}
                    </td>
                    <td className="inventory-secondary">
                      <Status status={item.disabled ? 'disabled' : 'enabled'} />
                    </td>
                  </>
                )}
              </tr>
            ))}
            {visibleLocal.map((key) => (
              <tr key={'local/' + key}>
                <th scope="row">
                  <div className="inventory-name">
                    <code>{key}</code>
                  </div>
                </th>
                <td>Local capacity</td>
                <td>
                  {resources.some((r) => r.key === key)
                    ? 'Shared resource takes precedence'
                    : 'Per host'}
                </td>
                {columns.visible.map((host) => (
                  <td key={host.key}>
                    {Object.hasOwn(host.capacity, key) ? (
                      <button
                        className="inventory-cell"
                        onClick={() => navigate('hosts', host.key)}
                        aria-label={(host.name || host.key) + ' ' + key + ' ' + host.capacity[key]}
                      >
                        {host.capacity[key]}
                      </button>
                    ) : (
                      '—'
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {matrix && (
        <p className="muted small-text inventory-key">
          A check marks an attachment. Hosts share each resource total. Numbers show local capacity.
        </p>
      )}
    </>
  )
}

function InventoryRoute({ activity, probes }: { activity: Activity; probes: Probes }) {
  const {
    route: { id, sub },
    snapshot: { definition },
    navigate,
  } = useWorkspace()
  const close = () => navigate('hosts')
  const showHost = (entry: Host) => navigate('hosts', entry.key)
  const showResource = (entry: Resource) => navigate('hosts', '~resource', entry.key)
  if (!id) return null
  if (id === '~new') return <HostEditor onClose={close} onSaved={showHost} />
  if (id === '~resource' && sub === '~new')
    return <ResourceEditor onClose={close} onSaved={showResource} />
  const host = definition.hosts.find((h) => h.key === id)
  if (host && sub === '~add')
    return (
      <ResourceEditor key={id} host={id} onClose={() => showHost(host)} onSaved={showResource} />
    )
  const item = id === '~resource' ? definition.resources.find((r) => r.key === sub) : host
  return item ? (
    <Details key={id + '/' + sub} item={item} activity={activity} probes={probes} />
  ) : (
    <Notice tone="warning">This inventory record is unavailable in this target.</Notice>
  )
}

const views = [
  { name: 'Hosts', icon: Network },
  { name: 'List', icon: List },
  { name: 'Matrix', icon: Grid3X3 },
] as const

export function HostsPage() {
  const { target } = useWorkspace()
  return <Inventory key={target.id} />
}

function Inventory() {
  const {
    snapshot: {
      definition: { hosts, resources },
    },
    navigate,
  } = useWorkspace()
  const [query, setQuery] = useState('')
  const [view, setView] = useState<(typeof views)[number]['name']>(
    !hosts.length && resources.length ? 'List' : 'Hosts',
  )
  const activity = useActivity()
  const probes = useProbes()
  const { ownerReason } = useAccessReasons()
  return (
    <div className="inventory-view">
      <PageHeader
        title={pages.hosts}
        description={
          count(hosts.length, 'host') + ' · ' + count(resources.length, 'shared resource')
        }
        actions={
          <>
            <Button
              icon={Plus}
              disabled={!!ownerReason}
              title={ownerReason}
              onClick={() => navigate('hosts', '~resource', '~new')}
            >
              Add resource
            </Button>
            <Button
              icon={Plus}
              variant="primary"
              disabled={!!ownerReason}
              title={ownerReason}
              onClick={() => navigate('hosts', '~new')}
            >
              Add host
            </Button>
          </>
        }
      />
      <div className="toolbar spread">
        <Search
          label="Search inventory"
          value={query}
          placeholder="Search hosts and resources…"
          onChange={setQuery}
        />
        <div className="inventory-switch" role="group" aria-label="Inventory view">
          {views.map(({ name, icon: Icon }) => (
            <button aria-pressed={name === view} key={name} onClick={() => setView(name)}>
              <Icon aria-hidden size={15} />
              {name}
            </button>
          ))}
        </div>
      </div>
      {activity.error && <Notice tone="warning">Reservations unavailable. {activity.error}</Notice>}
      {view === 'Hosts' ? (
        hosts.length ? (
          <HostTree query={query} activity={activity} probes={probes} />
        ) : (
          <Empty
            icon={Server}
            title="No hosts yet"
            description={
              !ownerReason
                ? 'Add a dedicated local or SSH host for build or test jobs. You can bind a profile later.'
                : 'A target owner can add dedicated local and SSH hosts.'
            }
          />
        )
      ) : (
        <ResourceTable query={query} matrix={view === 'Matrix'} activity={activity} />
      )}
      <InventoryRoute activity={activity} probes={probes} />
    </div>
  )
}
