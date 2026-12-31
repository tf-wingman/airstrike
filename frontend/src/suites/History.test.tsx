// @vitest-environment jsdom
import { expect, it, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { api } from '../api'
import { changes, History } from './History'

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
