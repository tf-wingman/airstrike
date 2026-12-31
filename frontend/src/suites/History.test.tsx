// @vitest-environment jsdom
import { expect, it, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import { changes, Diff, History } from './History'

it('shows both original integer literals when adjacent 64-bit values change', () => {
  const view = render(<Diff before='{"count":9007199254740992}' after='{"count":9007199254740993}'/>)
  expect(screen.getByText('count')).toBeTruthy()
  expect(screen.getByText('9007199254740992')).toBeTruthy()
  expect(screen.getByText('9007199254740993')).toBeTruthy()
  view.unmount()
})

it('matches ordered checks by ID and separates explicit null from an unresolved result', () => {
  const first = { id: 'a', expected: 2 }
  const second = { id: 'b' }
  expect(changes({ checks: [first, second] }, { checks: [{ ...second, expected: null }, first] })).toEqual([
    { path: ['checks', 'Order'], before: ['a', 'b'], after: ['b', 'a'] },
    { path: ['checks', 'b', 'expected'], before: undefined, after: null }
  ])
  expect(changes({ fixtures: { site: '1' } }, { fixtures: { site: '2' } })[0].path).toEqual(['fixtures', 'site'])
  expect(changes({ variants: [] }, { variants: [] })).toEqual([])
})

it('compares pinned assets and opens past snapshots by full Git revision', async () => {
  const user = userEvent.setup()
  const history = ['current', 'previous', 'initial'].map(revision =>
    ({ revision, author: 'dev', message: 'change ' + revision, time: '2026-01-01T12:00:00Z' }))
  const query = vi.spyOn(api, 'get').mockImplementation(async path => {
    if (path.startsWith('/api/history?')) return history
    const key = new URL(path, 'http://localhost').searchParams.get('revision')
    return { content: JSON.stringify({ guarantee: key }) }
  })
  const open = vi.fn()
  const view = render(<History endpoint="/api" path="cases/rename.json" revision="current" open={open}/>)
  expect(await screen.findByText('"previous"')).toBeTruthy()
  await user.selectOptions(screen.getByRole('combobox'), 'initial')
  expect(await screen.findByText('"initial"')).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'initial' }))
  expect(open).toHaveBeenCalledWith('initial')
  view.unmount()
  query.mockRestore()
})

it('reveals fixture content changes even when the version label is unchanged', async () => {
  const user = userEvent.setup()
  const query = vi.spyOn(api, 'get').mockImplementation(async path => {
    const url = new URL(path, 'http://localhost')
    const fixture = url.searchParams.get('path') === 'fixtures/owner.json'
    if (url.pathname.endsWith('/history')) return (fixture ? ['latest', 'past'] : ['latest']).map(revision =>
      ({ revision, author: 'dev', message: 'change', time: '2026-01-01T12:00:00Z' }))
    return { content: JSON.stringify({ version: '1', role: url.searchParams.get('revision') === 'latest' ? 'editor' : 'owner' }) }
  })
  const view = render(<History endpoint="/api" path="cases/rename.json" revision="latest"
    references={['fixtures/owner.json']} open={vi.fn()}/>)
  await user.selectOptions(screen.getByLabelText('Design file'), 'fixtures/owner.json')
  expect(await screen.findByText('"editor"')).toBeTruthy()
  expect(screen.getByText('"owner"')).toBeTruthy()
  expect(screen.queryByText('version')).toBeNull()
  view.unmount()
  query.mockRestore()
})
