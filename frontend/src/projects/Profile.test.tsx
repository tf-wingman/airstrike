// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import type { Profile as Account } from '../types'
import { Profile } from './Profile'

const workflow = { understand: true, inspect: true, scope: true, describe: true, implement: true, maintain: false }
const account: Account = { user: 'Designer', theme: 'material-dark', workflow }

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

function showProfile() {
  const fetch = vi.fn().mockResolvedValueOnce(Response.json(account))
  vi.stubGlobal('fetch', fetch)
  const setContext = vi.fn()
  const props = { setContext, navigate: vi.fn(), theme: account.theme, setTheme: vi.fn() }
  const { rerender } = render(<Profile {...props} />)
  return { fetch, setContext, props, rerender, user: userEvent.setup() }
}

test('all six stages load per user and saving one preserves other stages and the current theme', async () => {
  const { fetch, setContext, props, rerender, user } = showProfile()
  await screen.findByText(account.user)
  expect(screen.getAllByRole('radio', { name: 'Automatic', checked: true })).toHaveLength(5)
  expect(screen.getAllByRole('radio', { name: 'Wait for me', checked: true })).toHaveLength(1)
  const implement = within(screen.getByRole('radiogroup', { name: 'Implement tests' }))
  await user.click(implement.getByRole('radio', { name: 'Wait for me' }))
  expect(setContext).toHaveBeenLastCalledWith({ dirty: true })
  rerender(<Profile {...props} theme="solarized-dark" />)
  const next = { ...workflow, implement: false, scope: false }
  fetch.mockResolvedValueOnce(Response.json({ ...account, workflow: next }))
  await user.click(screen.getByRole('button', { name: 'Save workflow' }))
  expect(fetch).toHaveBeenCalledTimes(2)
  const [url, options] = fetch.mock.lastCall!
  expect(url).toEqual('/api/profile')
  expect(options.method).toEqual('PATCH')
  expect(JSON.parse(options.body)).toEqual({ workflow: { implement: false } })
  expect(setContext).toHaveBeenLastCalledWith({ dirty: false })
  expect(implement.getByRole('radio', { checked: true })).toBe(implement.getByLabelText('Wait for me'))
  const scope = within(screen.getByRole('radiogroup', { name: 'Decide scope and methods' }))
  expect(scope.getByRole('radio', { checked: true })).toBe(scope.getByLabelText('Wait for me'))
})

test('saving errors preserve the draft until the user discards it', async () => {
  const { fetch, user } = showProfile()
  const maintenance = within(await screen.findByRole('radiogroup', { name: /Analyze results/ }))
  await user.click(maintenance.getByLabelText('Automatic'))
  fetch.mockResolvedValueOnce(Response.json({ error: 'Try later' }, { status: 503 }))
  await user.click(screen.getByRole('button', { name: 'Save workflow' }))
  expect((await screen.findByRole('alert')).textContent).toContain('Try later')
  expect(maintenance.getByRole('radio', { checked: true })).toBe(maintenance.getByLabelText('Automatic'))
  await user.click(screen.getByRole('button', { name: 'Discard changes' }))
  expect(maintenance.getByRole('radio', { checked: true })).toBe(maintenance.getByLabelText('Wait for me'))
  expect(screen.queryByRole('alert')).toBeNull()
})
