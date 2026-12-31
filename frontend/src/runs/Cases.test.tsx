// @vitest-environment jsdom
import { useState } from 'react'
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it } from 'vitest'
import { Cases, choices, type Choice, type Tree } from './Cases'

afterEach(cleanup)

const tree: Tree = {
  revision: 'a',
  suites: [{ id: 'a', title: 'Accounts', case_ids: ['read'] }, { id: 'b', title: 'Access', case_ids: ['read', 'lock'] }],
  cases: [
    { id: 'read', title: 'Read', revision: 4, suite_id: 'a', variants: [{ id: 'viewer' }, { id: 'owner' }] },
    { id: 'lock', title: 'Lock', revision: 5, suite_id: 'b', variants: [{ id: 'owner' }] },
  ],
  profiles: [{ id: 'rust', runner: 'cargo' }, { id: 'api', runner: 'pytest' }],
  accepted: { read: 4, lock: 4 },
  bindings: [
    { case_id: 'read', variant_id: 'viewer', revision: 4, profile_id: 'rust' },
    { case_id: 'read', variant_id: 'owner', revision: 4, profile_id: 'api' },
    { case_id: 'lock', variant_id: 'owner', revision: 4, profile_id: 'api' },
  ],
}

function Picker() {
  const [selected, change] = useState<Choice[]>([])
  return <Cases tree={tree} rows={choices(tree)} selected={selected} onChange={change} />
}

it('requires an exact binding and acceptance revision', () => {
  expect(choices(tree).map(row => [row.runner, row.accepted])).toEqual([
    ['cargo test', true], ['pytest', true], ['No binding', false],
  ])
})

it('applies bulk selection only to visible variants and keeps cross-suite membership unique', async () => {
  const user = userEvent.setup()
  render(<Picker />)
  await user.selectOptions(screen.getByLabelText('Suite'), 'a')
  await user.click(screen.getByLabelText('Select all 2 visible variants'))
  await user.selectOptions(screen.getByLabelText('Suite'), 'b')
  expect(screen.getByText('2 of 3 variants selected')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Runner'), 'pytest')
  await user.click(screen.getByLabelText('Select all 1 visible variants'))
  await user.selectOptions(screen.getByLabelText('Runner'), '')
  await user.click(screen.getByLabelText('Selected only'))
  expect(screen.getByLabelText<HTMLInputElement>('read/viewer').checked).toBe(true)
  expect(screen.queryByLabelText('lock/owner')).toBeNull()
  expect(screen.queryByLabelText('read/owner')).toBeNull()
})
