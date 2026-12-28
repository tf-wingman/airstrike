// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { Appearance } from './appearance'
import { SessionGate } from './session'

const origin = 'https://server.example'

function mount() {
  render(
    <Appearance>
      <SessionGate>
        {(session) => <button onClick={session.signOut}>Sign out {session.me.name}</button>}
      </SessionGate>
    </Appearance>,
  )
}

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  sessionStorage.clear()
})

it('loads only a validated session, stores its token for that server and removes it on sign out', async () => {
  const fetch = vi.fn().mockImplementation((url: string) => {
    if (url === './airstrike.json') return Promise.resolve(Response.json({ apiOrigin: origin }))
    if (url === origin + '/api/v1/me') return Promise.resolve(Response.json({ name: 'Reader' }))
    if (url === origin + '/api/v1/catalog') return Promise.resolve(Response.json({ roles: [] }))
    throw new Error('Unexpected URL')
  })
  vi.stubGlobal('fetch', fetch)
  const user = userEvent.setup()
  mount()
  await user.type(await screen.findByLabelText('Access token'), 'fixture')
  await user.click(screen.getByRole('button', { name: 'Open workspace' }))
  const signOut = await screen.findByRole('button', { name: 'Sign out Reader' })
  expect(sessionStorage.getItem('airstrike.session:' + origin)).toBe('fixture')
  expect(localStorage.length).toBe(0)
  await user.click(signOut)
  expect(sessionStorage.length).toBe(0)
  expect(screen.queryByLabelText('Access token')).toBeTruthy()
})

it('clears expired tokens without requesting Target data', async () => {
  sessionStorage.setItem('airstrike.session:' + origin, 'expired')
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ apiOrigin: origin }))
    .mockImplementation(() => Promise.resolve(Response.json({}, { status: 401 })))
  vi.stubGlobal('fetch', fetch)
  mount()
  expect((await screen.findByRole('alert')).textContent).toContain('rejected')
  expect(sessionStorage.length).toBe(0)
  expect(fetch.mock.calls.some(([url]) => String(url).includes('targets'))).toBe(false)
})

it('allows retrying an interrupted reconnect without losing the session', async () => {
  sessionStorage.setItem('airstrike.session:' + origin, 'saved')
  vi.stubGlobal(
    'fetch',
    vi
      .fn()
      .mockResolvedValueOnce(Response.json({ apiOrigin: origin }))
      .mockRejectedValueOnce(new Error('offline'))
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce(Response.json({ name: 'Reader' }))
      .mockResolvedValueOnce(Response.json({ roles: [] })),
  )
  mount()
  await userEvent.click(await screen.findByRole('button', { name: 'Try again' }))
  expect(await screen.findByRole('button', { name: 'Sign out Reader' })).toBeTruthy()
  expect(sessionStorage.getItem('airstrike.session:' + origin)).toBe('saved')
})
