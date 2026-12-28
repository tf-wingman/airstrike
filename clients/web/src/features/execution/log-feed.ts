import { useEffect, useState } from 'react'
import type { LogEntry, LogPage } from '../../generated'
import { inaccessible } from './run-data'

type Read = (after: number, limit: number, signal: AbortSignal) => Promise<LogPage>
type Request = 'first' | 'previous' | 'next' | null

interface Feed {
  entries: LogEntry[]
  cursors: number[]
  next: number
  more: boolean
  following: boolean
  request: Request
  error: string
}

const pageSize = 200

// Hold just one page of potentially large messages. Sequence numbers may skip
// when a server-side job or attempt filter is active.
function query(feed: Feed) {
  if (feed.request === 'previous') {
    return { after: feed.cursors.at(-2) ?? 0, limit: pageSize }
  }
  if (feed.request === 'first') return { after: 0, limit: pageSize }
  return { after: feed.next, limit: pageSize - feed.entries.length || pageSize }
}

function received(feed: Feed, page: LogPage, live: boolean): Feed {
  const { after } = query(feed)
  const fresh: LogEntry[] = []
  let cursor = after
  for (const entry of page.entries) {
    if (entry.sequence <= cursor) continue
    fresh.push(entry)
    cursor = Number(entry.sequence)
  }
  const next = Math.max(Number(page.next), cursor)
  if (page.more && next <= after) throw new Error('The log cursor did not advance.')
  const previous = feed.request === 'previous'
  const first = feed.request === 'first'
  const advance = feed.entries.length === pageSize && fresh.length > 0
  let cursors = feed.cursors
  if (previous) cursors = cursors.slice(0, -1)
  else if (first) cursors = [0]
  else if (advance) cursors = [...cursors, after]
  return {
    entries:
      first || previous || advance
        ? fresh
        : fresh.length
          ? [...feed.entries, ...fresh]
          : feed.entries,
    cursors,
    next,
    more: page.more,
    following: feed.following && (live || page.more),
    request: null,
    error: '',
  }
}

// The owning component is keyed by Target, run, job and attempt. Changing
// scope aborts pending reads and drops both buffered rows and cursors.
export function useLogFeed(read: Read, live: boolean) {
  const [feed, setFeed] = useState<Feed>({
    entries: [],
    cursors: [0],
    next: 0,
    more: false,
    following: live,
    request: 'first',
    error: '',
  })

  useEffect(() => {
    if (!feed.request && !feed.following) return
    const controller = new AbortController()
    const { signal } = controller
    const load = async () => {
      const { after, limit } = query(feed)
      try {
        const page = await read(after, limit, signal)
        if (!signal.aborted) setFeed(received(feed, page, live))
      } catch (err) {
        if (!signal.aborted) {
          const denied = inaccessible(err)
          setFeed({
            ...feed,
            ...(denied && { entries: [], cursors: [0], next: 0, more: false }),
            error: err instanceof Error ? err.message : 'Log read failed.',
            request: null,
            following: !denied && feed.following && live,
          })
        }
      }
    }
    // Drain the final page when a live job finishes, even if a poll was pending.
    const delay = feed.request || !live ? 0 : feed.error ? 5000 : feed.more ? 0 : 1500
    const timer = window.setTimeout(load, delay)
    return () => {
      window.clearTimeout(timer)
      controller.abort()
    }
  }, [feed, read, live])

  function request(request: Request, following = false) {
    setFeed((current) => ({ ...current, request, following }))
  }

  return {
    ...feed,
    first: () => request('first'),
    previous: () => request('previous'),
    nextPage: () => request('next'),
    pause: () => request(null),
    follow: () => request('next', true),
  }
}
