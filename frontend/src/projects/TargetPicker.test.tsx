// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import type { Target } from '../types'
import { TargetPicker } from './TargetPicker'

const hosts: Target[] = [
  { id: 'local', build: 'head', runners: ['pytest'], capabilities: [], resources: [] },
  { id: 'worker', build: '42', runners: ['cargo'], capabilities: ['linux'], resources: ['scratch'] },
]

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

test('only user-selected configured target IDs are authorized', async () => {
  const user = userEvent.setup()
  const onChange = vi.fn()
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue(Response.json(hosts)))
  const { rerender } = render(<TargetPicker selected={[]} onChange={onChange} />)
  await screen.findByText('Resources · scratch')
  expect(screen.getByText('0 of 2 selected')).toBeTruthy()
  expect(screen.queryByRole('checkbox', { checked: true })).toBeNull()
  await user.click(screen.getByRole('checkbox', { name: 'worker' }))
  expect(onChange).toHaveBeenLastCalledWith(['worker'])
  rerender(<TargetPicker selected={['worker']} onChange={onChange} />)
  expect(screen.getByText('1 of 2 selected')).toBeTruthy()
  await user.click(screen.getByRole('checkbox', { name: 'local' }))
  expect(onChange).toHaveBeenLastCalledWith(['worker', 'local'])
})

test('a failed lookup and a retired host do not silently change the saved selection', async () => {
  const user = userEvent.setup()
  const onChange = vi.fn()
  vi.stubGlobal('fetch', vi.fn()
    .mockRejectedValueOnce(new Error('Offline'))
    .mockResolvedValueOnce(Response.json(hosts)))
  render(<TargetPicker selected={['retired']} onChange={onChange} />)
  expect((await screen.findByRole('alert')).textContent).toContain('retired')
  await user.click(screen.getByRole('button', { name: 'Retry' }))
  const missing = await screen.findByRole('checkbox', { name: 'retired', checked: true })
  expect(screen.getByText('0 of 2 selected')).toBeTruthy()
  expect(onChange).not.toHaveBeenCalled()
  await user.click(missing)
  expect(onChange).toHaveBeenCalledWith([])
})
