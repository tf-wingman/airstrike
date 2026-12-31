import { afterEach, expect, it, vi } from 'vitest'
import { requestId } from './requestId'

afterEach(() => vi.unstubAllGlobals())

it('creates distinct version 4 request IDs on an HTTP LAN workspace', () => {
  vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) })
  const id = requestId()
  expect(id).toMatch(/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/)
  expect(requestId()).not.toBe(id)
})
