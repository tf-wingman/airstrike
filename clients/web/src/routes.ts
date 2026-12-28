import { useSyncExternalStore } from 'react'

export const pages = {
  overview: 'Overview',
  chat: 'Chat',
  hosts: 'Hosts & resources',
  matrix: 'Action matrix',
  cases: 'Test cases',
  campaigns: 'Campaigns',
  runs: 'Runs',
  results: 'Results',
  incidents: 'Incidents',
  agents: 'Agents',
  programs: 'Programs',
  settings: 'Target settings',
} as const

export type Page = keyof typeof pages
export type TargetRoute = { targetId: string; page: Page; id?: string; sub?: string }
export type Route = TargetRoute | { page: 'targets' | 'missing' }

export const uuid = /^[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12}$/i

export function pathFor(targetId: string, page: Page = 'overview', id?: string, sub?: string) {
  const parts = ['targets', targetId, page]
  if (id || sub) parts.push(id ?? '')
  if (sub) parts.push(sub)
  return '#/' + parts.map(encodeURIComponent).join('/')
}

export function parseRoute(hash: string): Route {
  if (['', '#', '#/', '#/targets', '#/targets/'].includes(hash)) return { page: 'targets' }
  const [prefix, base, targetId, page = 'overview', id, sub, ...extra] = hash.split('/')
  if (
    prefix !== '#' ||
    base !== 'targets' ||
    !uuid.test(targetId) ||
    !Object.hasOwn(pages, page) ||
    extra.length
  )
    return { page: 'missing' }
  try {
    return {
      targetId: targetId.toLowerCase(),
      page: page as Page,
      id: id ? decodeURIComponent(id) : undefined,
      sub: sub ? decodeURIComponent(sub) : undefined,
    }
  } catch {
    return { page: 'missing' }
  }
}

function subscribe(onChange: () => void) {
  window.addEventListener('hashchange', onChange)
  return () => window.removeEventListener('hashchange', onChange)
}

export function useRoute() {
  return parseRoute(useSyncExternalStore(subscribe, () => location.hash))
}
