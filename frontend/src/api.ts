import { useCallback, useEffect, useState } from 'react'
import { jsonBody, parseJson } from './json'

export class ApiError extends Error {
  readonly status: number

  constructor(status: number, detail: string) {
    super(detail)
    this.status = status
  }
}

export function message(error: unknown): string {
  return error instanceof Error ? error.message : 'The request failed.'
}

type Method = 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE'

async function request<T>(method: Method, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  if (!path.startsWith('/api/')) throw new Error('Use an AirStrike API path.')
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (method !== 'GET') {
    headers['Content-Type'] = 'application/json'
    headers['X-AirStrike'] = '1'
  }
  const response = await fetch(path, {
    method, headers, signal, body: jsonBody(body), redirect: 'error',
  })
  if (!response.ok) {
    const detail = await response.text().then(text => parseJson(text)).catch(() => null)
    const error = detail && typeof detail === 'object' && 'error' in detail ? detail.error : null
    throw new ApiError(response.status, typeof error === 'string' ? error : `Request failed (HTTP ${response.status}).`)
  }
  if (response.status === 204) return undefined as T
  return parseJson(await response.text(), 'response') as T
}

export const api = {
  get: <T>(path: string, signal?: AbortSignal) => request<T>('GET', path, undefined, signal),
  post: <T>(path: string, body?: unknown) => request<T>('POST', path, body),
  patch: <T>(path: string, body?: unknown) => request<T>('PATCH', path, body),
  put: <T>(path: string, body?: unknown) => request<T>('PUT', path, body),
  delete: <T>(path: string, body?: unknown) => request<T>('DELETE', path, body),
}

interface Resource<T> {
  path: string
  data?: T
  loading: boolean
  error: string | null
}

/** Keep data visible during a refresh. Never display one product or revision under another path. */
export function useResource<T>(path: string | null, refreshKey = 0) {
  const [resource, setResource] = useState<Resource<T>>()
  const [version, setVersion] = useState(0)
  const reload = useCallback(() => setVersion(value => value + 1), [])
  // A write can return the whole updated resource. Ignore a pending, older read.
  const replace = useCallback((data: T) => {
    setResource(old => old?.path === path ? { ...old, data, loading: false, error: null } : old)
  }, [path])

  useEffect(() => {
    if (path === null) {
      setResource(undefined)
      return
    }
    const controller = new AbortController()
    const { signal } = controller
    setResource(old => ({ path, data: old?.path === path ? old.data : undefined, loading: true, error: null }))
    api.get<T>(path, signal).then(data => {
      if (!signal.aborted) setResource(old => old?.loading ? { path, data, loading: false, error: null } : old)
    }).catch(reason => {
      if (!signal.aborted) setResource(old => old?.loading ? { ...old, loading: false, error: message(reason) } : old)
    })
    return () => controller.abort()
  }, [path, refreshKey, version])

  const current = resource?.path === path ? resource : undefined
  return {
    data: current?.data,
    loading: current?.loading ?? path !== null,
    error: current?.error ?? null,
    reload, replace,
  }
}
