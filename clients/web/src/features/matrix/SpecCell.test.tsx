// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { SpecMatrix } from '../../generated'
import { BulkTick, SpecCell } from './SpecCell'

afterEach(cleanup)
const matrix: SpecMatrix = {
  name: 'Read',
  description: '',
  key: 'read',
  dimensions: ['user'],
  values: {},
  columns: ['action:read'],
  variants: [
    { config: { user: 'one' }, cells: { 'action:read': 'required' } },
    { config: { user: 'two' }, cells: { 'action:read': 'off' } },
    { config: { user: 'three' }, cells: { 'action:read': 'not_applicable' } },
  ],
}

it('distinguishes a mixed group and skips inapplicable cells', async () => {
  const change = vi.fn()
  const area = { rows: [0, 1, 2], columns: matrix.columns }
  render(
    <BulkTick matrix={matrix} area={area} label="Read column" change={change} disabled={false} />,
  )
  const checkbox = screen.getByRole('checkbox', { name: 'Read column' })
  expect(checkbox.getAttribute('aria-checked')).toBe('mixed')
  expect(checkbox.title).toContain('Tick 1 · 1 skipped')
  await userEvent.click(checkbox)
  expect(change).toHaveBeenCalledWith(area, 'required')
})

it('uses Space to toggle, Enter to inspect and arrows to move between requirements', async () => {
  const user = userEvent.setup()
  const props = {
    change: vi.fn(),
    inspect: vi.fn(),
    frozen: false,
    changed: false,
    disabled: false,
  }
  render(
    <table>
      <thead>
        <tr>
          <th>User</th>
          <th>Write</th>
          <th>Read</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <th>Two</th>
          <SpecCell {...props} label="Write" focusable />
          <SpecCell {...props} label="Read" intent="required" focusable={false} />
        </tr>
      </tbody>
    </table>,
  )
  await user.tab()
  expect(document.activeElement).toBe(screen.getByRole('checkbox', { name: /Write · Undecided/ }))
  await user.keyboard(' {ArrowRight}{Enter}')
  expect(props.change.mock.calls).toEqual([['required']])
  expect(props.inspect).toHaveBeenCalledOnce()
  expect(document.activeElement).toBe(screen.getByRole('checkbox', { name: /Read · Required/ }))
  await user.keyboard(' ')
  expect(props.change).toHaveBeenLastCalledWith('off')
})
it('makes an unselected cell inspectable without awarding a verdict and marks active failures', async () => {
  const props = {
    change: vi.fn(),
    inspect: vi.fn(),
    frozen: true,
    changed: false,
    focusable: true,
    disabled: false,
  }
  render(
    <table>
      <tbody>
        <tr>
          <th>User</th>
          <SpecCell {...props} label="Write" intent="off" />
          <SpecCell
            {...props}
            label="Read"
            intent="required"
            result={{ light: 'fail', active: true, gap: false, detail: '1 fail, 1 running' }}
          />
        </tr>
      </tbody>
    </table>,
  )
  expect(screen.queryByRole('checkbox')).toBeNull()
  const outside = screen.getByRole('button', { name: 'Write · Unticked' })
  expect(outside.querySelector('.status-light')).toBeNull()
  const failing = screen.getByRole('button', { name: /Read · Fail · 1 fail, 1 running/ })
  expect(failing.querySelectorAll('.status-light').length).toBe(2)
  await userEvent.click(outside)
  expect(props.inspect).toHaveBeenCalledOnce()
  expect(props.change).not.toHaveBeenCalled()
})
