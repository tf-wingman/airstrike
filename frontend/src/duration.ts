export function duration(ms: number) {
  if (ms < 1000) return ms + ' ms'
  const hours = Math.floor(ms / 3_600_000)
  const minutes = Math.floor(ms / 60_000) % 60
  const seconds = (ms % 60_000) / 1000
  return [hours && hours + ' h', (minutes || hours) && minutes + ' min', seconds + ' s']
    .filter(Boolean).join(' ')
}

export function seconds(value: number) {
  if (value === 0) return '0 s'
  if (value % 3600 === 0) return value / 3600 + ' h'
  if (value % 60 === 0) return value / 60 + ' min'
  return duration(value * 1000)
}
