import { useState } from 'react'
import { CalendarClock, Pause, Pencil, Play, Trash2 } from 'lucide-react'
import { api, message, useResource } from '../api'
import type { PageProps } from '../types'
import { SelectionInfo, Timestamp, useRefresh } from './Overview'
import { projectPath, purposes, schedulePath, type Schedule } from './campaign'

export function Schedules({ product, navigate, refreshKey }: PageProps) {
  const path = projectPath(product.id) + '/schedules'
  const { data, loading, reload, error } = useResource<Schedule[]>(path, refreshKey)
  const [pending, setPending] = useState(false)
  const [failure, setFailure] = useState('')
  useRefresh(reload, !loading && data?.some(item => item.enabled) ? 30_000 : null)

  async function change(item: Schedule, action: 'toggle' | 'delete') {
    const { name, selection, cron, timezone, enabled } = item
    const url = schedulePath(projectPath(product.id), item)
    if (action === 'delete' && !window.confirm('Delete “' + name + '”? Previous runs and reports will remain available.')) return
    setPending(true)
    setFailure('')
    try {
      if (action === 'delete') await api.delete(url)
      else await api.put(url, { name, selection, cron, timezone, enabled: !enabled })
      reload()
    } catch (reason) {
      setFailure(message(reason))
    } finally {
      setPending(false)
    }
  }

  if (!data && !error) return <p role="status">Loading schedules…</p>
  return <div className="stack">
    {(failure || error) && <div className="error" role="alert">
      {failure || error} <button className="link" onClick={() => { setFailure(''); reload() }}>Refresh</button>
    </div>}
    {!data?.length && !error && <div className="empty">
      <CalendarClock size={32} aria-hidden="true" />
      <h2>No schedules</h2>
      <p className="muted">Create a schedule to run selected tests automatically, even when this page is closed.</p>
    </div>}
    {data?.map(item => <section className="run-schedule" key={item.id}>
      <div>
        <h2>{item.name}</h2>
        <p className="muted">{purposes[item.selection.purpose]} · {item.selection.targets.join(', ')}</p>
        <SelectionInfo selection={item.selection} />
      </div>
      <div>
        <strong>{item.enabled ? 'Enabled' : 'Paused'}</strong> · <code>{item.cron}</code> · {item.timezone}
        <p>Next run · {item.next_run ? <Timestamp value={item.next_run} zone={item.timezone} /> :
          item.enabled ? 'Unavailable' : 'Paused'}</p>
      </div>
      <div className="actions">
        <button disabled={pending || loading} onClick={() => void change(item, 'toggle')}>
          {item.enabled ? <Pause aria-hidden="true" /> : <Play aria-hidden="true" />}
          {item.enabled ? 'Pause' : 'Enable'}
        </button>
        <button disabled={pending} onClick={() => navigate('runs', { action: 'schedule', schedule: item.id })}>
          <Pencil aria-hidden="true" />Edit
        </button>
        <button className="danger" disabled={pending || loading} onClick={() => void change(item, 'delete')}>
          <Trash2 aria-hidden="true" />Delete
        </button>
      </div>
      {item.last_error && <p className="error">{item.last_error}</p>}
    </section>)}
  </div>
}
