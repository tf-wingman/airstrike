import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowDownToLine,
  ChevronLeft,
  ChevronRight,
  Download,
  Pause,
  Play,
  RefreshCw,
  SlidersHorizontal,
} from 'lucide-react'
import type { LogEntry } from '../../generated'
import { Button, Field, Notice, Search, shortId, timestamp } from '../../ui'
import { saveFile } from './download'
import { useLogFeed } from './log-feed'
import { displayOutput, Output, searchPattern } from './output'
import './logs.css'

interface LogViewerProps {
  read: Parameters<typeof useLogFeed>[0]
  live: boolean
  initialStep?: string
  compact?: boolean
}

const clock = new Intl.DateTimeFormat(undefined, {
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  fractionalSecondDigits: 3,
  hourCycle: 'h23',
})

const fields = { phase: 'Phase', source: 'Source', step_key: 'Step', level: 'Severity' }
const noFilters = { phase: '', source: '', step_key: '', level: '', start: '', end: '' }

// Executor preparation steps use reserved keys outside the case namespace.
function phase(step: string) {
  if (step === '_build') return 'Build'
  if (step === '_fixture') return 'Fixture'
  if (step === '_cleanup') return 'Cleanup'
  return step ? 'Case' : 'Run'
}

// Export only the selected page of authorized, redacted log fields. Keep
// identifiers and original timestamps alongside the same inert text as the UI.
function saveLogs(entries: LogEntry[]) {
  const first = entries[0]
  if (!first) return
  const rows = entries.map((entry) => ({
    sequence: entry.sequence,
    run_id: entry.run_id,
    job_id: entry.job_id,
    attempt_id: entry.attempt_id,
    observed_at: entry.observed_at,
    source: displayOutput(entry.source),
    level: displayOutput(entry.level),
    step_key: displayOutput(entry.step_key),
    message: displayOutput(entry.message),
  }))
  saveFile(
    new Blob([JSON.stringify(rows, null, 2)], { type: 'application/json;charset=utf-8' }),
    'airstrike-logs-' + first.run_id + '-' + first.sequence + '.json',
  )
}

export function LogViewer({ read, live, initialStep, compact }: LogViewerProps) {
  const feed = useLogFeed(read, live)
  const [query, setQuery] = useState('')
  const [showFilters, setShowFilters] = useState(!!initialStep && !compact)
  const [filters, setFilters] = useState({ ...noFilters, step_key: initialStep ?? '' })
  const [seek, setSeek] = useState<'previous' | 'next' | null>(initialStep && !live ? 'next' : null)
  const viewport = useRef<HTMLDivElement>(null)
  const pattern = useMemo(() => searchPattern(query), [query])
  const visible = useMemo(() => {
    const start = Date.parse(filters.start)
    const end = Date.parse(filters.end)
    return feed.entries.filter((entry) => {
      const time = Date.parse(entry.observed_at)
      return (
        (!filters.phase || filters.phase === phase(entry.step_key)) &&
        (!filters.source || filters.source === entry.source) &&
        (!filters.level || filters.level === entry.level) &&
        (!filters.step_key || filters.step_key === entry.step_key) &&
        !(time < start || time > end) &&
        (!pattern || pattern.test(displayOutput(entry.message)))
      )
    })
  }, [feed.entries, filters, pattern])
  const filterCount = Object.values(filters).filter(Boolean).length
  const busy = !!feed.request
  const invalidRange = Date.parse(filters.start) > Date.parse(filters.end)

  // Keep one page in memory and follow server cursors to the next match.
  // Opening a completed step should reach its first log even after long setup.
  useEffect(() => {
    if (!seek || busy) return
    if (feed.error || visible.length || invalidRange) setSeek(null)
    else if (seek === 'next' && feed.more) feed.nextPage()
    else if (seek === 'previous' && feed.cursors.length > 1) feed.previous()
    else setSeek(null)
  }, [seek, busy, feed, visible.length, invalidRange])

  useEffect(() => {
    if (viewport.current) viewport.current.scrollTop = 0
  }, [feed.cursors])

  // A long observation can put even the first line below a drawer's footer.
  // Reveal the initial output area once, without following later filter edits.
  useEffect(() => {
    if (compact) viewport.current?.scrollIntoView?.({ block: 'nearest' })
  }, [compact])

  useEffect(() => {
    if (feed.following && viewport.current)
      viewport.current.scrollTop = viewport.current.scrollHeight
  }, [feed.following, feed.next])

  return (
    <section className="execution-log" aria-label="Logs" data-compact={compact}>
      <div className="toolbar">
        <Search
          value={query}
          onChange={setQuery}
          placeholder="Search log messages…"
          label="Search log messages"
        />
        <Button
          icon={SlidersHorizontal}
          aria-expanded={showFilters}
          onClick={() => setShowFilters(!showFilters)}
        >
          Filters{filterCount > 0 && ' (' + filterCount + ')'}
        </Button>
        {seek ? (
          <Button
            onClick={() => {
              setSeek(null)
              feed.pause()
            }}
          >
            Stop search
          </Button>
        ) : feed.following ? (
          <Button icon={Pause} onClick={feed.pause}>
            Pause follow
          </Button>
        ) : live ? (
          <Button icon={Play} onClick={feed.follow}>
            Follow live
          </Button>
        ) : (
          feed.more && (
            <Button icon={ArrowDownToLine} onClick={feed.follow}>
              Jump to end
            </Button>
          )
        )}
        {(query || filterCount > 0) && (
          <Button
            variant="quiet"
            onClick={() => {
              setFilters(noFilters)
              setQuery('')
            }}
          >
            Clear all
          </Button>
        )}
      </div>
      {showFilters && (
        <div className="execution-log-filters">
          {Object.entries(fields).map(([name, label]) => {
            const field = name as keyof typeof fields
            const choices = new Set([
              ...feed.entries.map((entry) =>
                field === 'phase' ? phase(entry.step_key) : entry[field],
              ),
              filters[field],
            ])
            return (
              <Field key={field} label={label}>
                <select
                  value={filters[field]}
                  onChange={(e) => setFilters({ ...filters, [field]: e.target.value })}
                >
                  <option value="">All</option>
                  {[...choices]
                    .filter(Boolean)
                    .sort()
                    .map((value) => (
                      <option key={value} value={value}>
                        {displayOutput(value)}
                      </option>
                    ))}
                </select>
              </Field>
            )
          })}
          {(['start', 'end'] as const).map((field) => (
            <Field key={field} label={field === 'start' ? 'From (local)' : 'Through (local)'}>
              <input
                type="datetime-local"
                step="0.001"
                value={filters[field]}
                onChange={(e) => setFilters({ ...filters, [field]: e.target.value })}
              />
            </Field>
          ))}
        </div>
      )}
      {invalidRange && <Notice tone="warning">The end time must follow the start time.</Notice>}
      {!invalidRange && (query || filterCount > 0) && (feed.more || feed.cursors.length > 1) && (
        <div className="toolbar">
          {feed.cursors.length > 1 && (
            <Button
              small
              disabled={busy}
              icon={ChevronLeft}
              onClick={() => {
                setSeek('previous')
                feed.previous()
              }}
            >
              Earlier matches
            </Button>
          )}
          {feed.more && (
            <Button
              small
              disabled={busy}
              icon={ChevronRight}
              onClick={() => {
                setSeek('next')
                feed.nextPage()
              }}
            >
              Later matches
            </Button>
          )}
        </div>
      )}
      {feed.error && (
        <Notice tone="warning">
          Log updates interrupted. {feed.error} {feed.following && 'Reconnecting…'}
        </Notice>
      )}
      {compact && !showFilters && filters.step_key && (
        <div className="muted small-text">
          Step{' '}
          <code>
            <Output text={filters.step_key} />
          </code>
        </div>
      )}
      <div
        ref={viewport}
        className="execution-output"
        role="region"
        aria-label="Log output"
        tabIndex={0}
      >
        {!visible.length && (
          <div className="muted">
            {busy
              ? 'Reading logs…'
              : feed.entries.length
                ? 'No matching entries on this page.'
                : feed.error
                  ? 'Output unavailable.'
                  : 'No log entries recorded yet.'}
          </div>
        )}
        {visible.map((entry) => (
          <div className="execution-log-line" key={entry.sequence}>
            <span className="subtle">#{entry.sequence}</span>
            <time title={timestamp(entry.observed_at)} dateTime={entry.observed_at}>
              {clock.format(Date.parse(entry.observed_at))}
            </time>
            <span className="execution-log-level" data-level={entry.level.toLowerCase()}>
              <Output text={entry.level || '—'} />
            </span>
            <span className="execution-log-source">
              <Output text={[entry.source, entry.step_key].filter(Boolean).join(' · ') || '—'} />
              {entry.attempt_id && (
                <span title={entry.attempt_id}> / {shortId(entry.attempt_id)}</span>
              )}
            </span>
            <span className="execution-log-message">
              <Output text={entry.message} pattern={pattern} />
            </span>
          </div>
        ))}
      </div>
      <div className="toolbar">
        <span className="muted small-text">
          Page {feed.cursors.length} · {visible.length} of {feed.entries.length} entries
        </span>
        {visible.length > 0 && !feed.error && (
          <Button
            small
            icon={Download}
            disabled={busy}
            title="Download visible entries on this page as JSON"
            onClick={() => saveLogs(visible)}
          >
            Save visible logs
          </Button>
        )}
        {feed.cursors.length > 2 && (
          <Button small disabled={busy} onClick={feed.first}>
            First page
          </Button>
        )}
        {feed.cursors.length > 1 && (
          <Button small icon={ChevronLeft} disabled={busy} onClick={feed.previous}>
            Previous
          </Button>
        )}
        {feed.more ? (
          <Button small icon={ChevronRight} busy={busy} onClick={feed.nextPage}>
            Next
          </Button>
        ) : (
          <Button
            small
            icon={RefreshCw}
            busy={busy}
            onClick={feed.following ? feed.follow : feed.nextPage}
          >
            Refresh logs
          </Button>
        )}
      </div>
    </section>
  )
}
