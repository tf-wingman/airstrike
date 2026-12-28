export function errorMessage(error: unknown) {
  if (error instanceof Error) return error.message
  if (typeof error === 'string' && error.trim()) return error
  return 'The request could not be completed. Try again.'
}

// UUIDv7 starts with the creation time, often shared by neighboring jobs.
export function shortId(value: string) {
  return value.length > 10 ? value.slice(-8) : value
}

const localDate = new Intl.DateTimeFormat(undefined, {
  dateStyle: 'medium',
  timeStyle: 'medium',
})

export function timestamp(iso: string) {
  const time = Date.parse(iso)
  return Number.isFinite(time) ? localDate.format(time) : '—'
}

export function timeAgo(iso: string) {
  const seconds = Math.floor((Date.now() - Date.parse(iso)) / 1000)
  if (!Number.isFinite(seconds)) return '—'
  if (seconds < -60) return timestamp(iso)
  if (seconds < 60) return 'Just now'
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ago`
  if (seconds < 86400 * 30) return `${Math.floor(seconds / 86400)}d ago`
  return new Date(iso).toLocaleDateString()
}

export function duration(ms: number) {
  if (ms < 0 || !Number.isFinite(ms)) return '—'
  if (ms < 1000) return `${Math.floor(ms)} ms`
  if (ms < 60_000) return `${Math.floor(ms / 100) / 10}s`
  const minutes = Math.floor(ms / 60_000)
  if (minutes < 60) return `${minutes}m ${Math.floor((ms % 60_000) / 1000)}s`
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`
}

export function humanize(key: string) {
  const label = key.replaceAll('_', ' ').trim()
  return label ? label[0].toUpperCase() + label.slice(1) : '—'
}
