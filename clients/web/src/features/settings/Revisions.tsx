import { useMemo, useState } from 'react'
import { History, RefreshCw } from 'lucide-react'
import { pathFor } from '../../routes'
import { Button, Empty, IconButton, Notice, Search, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRead } from '../agents/useRead'
import { RevisionInspector } from './RevisionInspector'

const batch = 50

export function Revisions() {
  const { api, target, route } = useWorkspace()
  const { data, loading, error, reload } = useRead(
    target.id,
    (signal) => api.revisions(signal),
    target.revision,
  )
  const [query, setQuery] = useState('')
  const [limit, setLimit] = useState(batch)
  const records = useMemo(() => (data ?? []).toSorted((a, b) => b.revision - a.revision), [data])
  const needle = query.trim().toLowerCase()
  const visible = records.filter((record) =>
    [String(record.revision), record.reason, record.actor, record.digest].some((field) =>
      field.toLowerCase().includes(needle),
    ),
  )

  return (
    <section className="settings-section stack">
      <div className="settings-heading">
        <div className="settings-copy">
          <h2>Definition history</h2>
          <p>Open a revision to compare records, export its JSON or review a restore.</p>
        </div>
        <div className="toolbar">
          <Search
            placeholder="Search revisions…"
            value={query}
            onChange={(value) => {
              setLimit(batch)
              setQuery(value)
            }}
          />
          <IconButton label="Refresh revisions" icon={RefreshCw} onClick={reload} busy={loading} />
        </div>
      </div>
      {error && <Notice tone="danger">{error}</Notice>}
      {loading && !data && <p role="status">Loading revisions…</p>}
      {data &&
        (visible.length ? (
          <>
            <div className="table-wrap">
              <table className="settings-history" aria-label="Definition history">
                <thead>
                  <tr>
                    <th>Revision</th>
                    <th>Reason</th>
                    <th>Author</th>
                    <th>Created</th>
                    <th>Digest</th>
                  </tr>
                </thead>
                <tbody>
                  {visible.slice(0, limit).map((record) => (
                    <tr key={record.revision}>
                      <td>
                        <a
                          href={pathFor(
                            target.id,
                            'settings',
                            'revisions',
                            String(record.revision),
                          )}
                        >
                          Revision {record.revision}
                        </a>
                        {record.revision === target.revision && (
                          <div className="muted small-text">Current</div>
                        )}
                      </td>
                      <td>{record.reason || '—'}</td>
                      <td>{record.actor}</td>
                      <td>
                        <time dateTime={record.created_at}>{timestamp(record.created_at)}</time>
                      </td>
                      <td>
                        <code title={record.digest}>{record.digest.slice(0, 12)}</code>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {visible.length > limit && (
              <Button small onClick={() => setLimit((value) => value + batch)}>
                Show more ({visible.length - limit} remaining)
              </Button>
            )}
          </>
        ) : (
          <Empty
            icon={History}
            title={needle ? 'No matching revisions' : 'No recorded revisions'}
            action={
              needle && (
                <Button small onClick={() => setQuery('')}>
                  Clear search
                </Button>
              )
            }
          />
        ))}
      {route.sub && (
        <RevisionInspector
          key={route.sub}
          number={/^\d+$/.test(route.sub) ? Number(route.sub) : NaN}
          records={records}
        />
      )}
    </section>
  )
}
