// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { App } from './app'
import { sample } from './features/execution/tests/sample'
import { pathFor } from './routes'

const id = '0194403d-3000-729d-8bc8-943947110798'
const prefix = '/api/v1/targets/' + id

function mount(allowed: boolean) {
  const { plan } = sample()
  const target = {
    id,
    name: 'Example',
    revision: 1,
    access: 'owner',
    source_revision: 'commit',
    archived: false,
  }
  const endpoints: Record<string, unknown> = {
    './airstrike.json': { apiOrigin: '' },
    '/api/v1/me': { name: 'Tester', admin: true },
    '/api/v1/catalog': { roles: [] },
    '/api/v1/targets': [target],
    [prefix]: { target, definition: plan.definition },
    [prefix + '/events']: { entries: [], next: 0, more: false },
    [prefix + '/bindings']: [],
    [prefix + '/runs']: [],
  }
  vi.stubGlobal(
    'fetch',
    vi.fn((raw: string) => {
      const key = raw.startsWith('.') ? raw : new URL(raw).pathname
      if (key === prefix && !allowed)
        return Promise.resolve(Response.json({ message: 'Restricted' }, { status: 403 }))
      return Promise.resolve(Response.json(endpoints[key]))
    }),
  )
  vi.stubGlobal('scrollTo', vi.fn())
  sessionStorage.setItem('airstrike.session:' + location.origin, 'fixture')
  location.hash = pathFor(id)
  render(<App />)
}

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  sessionStorage.clear()
})

it('opens the authorized workspace on a deep link and returns to the directory', async () => {
  const user = userEvent.setup()
  mount(true)
  await screen.findByRole('heading', { name: 'Overview' })
  expect(screen.queryByRole('link', { name: 'Chat' })).toBeNull()
  const toggle = screen.getByRole('button', { name: 'Open chat' })
  await user.click(toggle)
  expect(await screen.findByRole('complementary', { name: 'Chat' })).toBeTruthy()
  expect(location.hash).toBe(pathFor(id))
  expect(screen.getByRole('heading', { name: 'Overview' })).toBeTruthy()
  await user.keyboard('{Control>}{Shift>}l{/Shift}{/Control}')
  expect(toggle.getAttribute('aria-expanded')).toBe('false')
  await user.click(screen.getByRole('link', { name: 'All Targets' }))
  expect(await screen.findByRole('heading', { name: 'Targets' })).toBeTruthy()
})

it('does not open the workspace when the server denies a deep link', async () => {
  mount(false)
  expect(await screen.findByText('Restricted')).toBeTruthy()
  expect(screen.queryByRole('navigation')).toBeNull()
})
