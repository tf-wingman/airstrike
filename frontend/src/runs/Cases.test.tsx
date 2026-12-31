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
  profiles: [{ id: 'rust', runner: 'cargo', targets: ['a'] }, { id: 'api', runner: 'pytest', targets: ['b'] }],
  accepted: { read: 4, lock: 4 },
  bindings: [
    { case_id: 'read', variant_id: 'viewer', revision: 4, profile_id: 'rust' },
    { case_id: 'read', variant_id: 'owner', revision: 4, profile_id: 'api' },
    { case_id: 'lock', variant_id: 'owner', revision: 4, profile_id: 'api' },
  ],
}

const a = { id: 'a', runners: ['cargo'] }
const b = { id: 'b', runners: ['pytest'] }

function Picker({ data = tree, initial = [] }: { data?: Tree; initial?: Choice[] }) {
  const [selected, change] = useState<Choice[]>(initial)
  return <Cases tree={data} rows={choices(data, [a, b])} selected={selected} onChange={change} />
}

it('requires an exact binding and acceptance revision', () => {
  expect(choices(tree, [a, b]).map(row => [row.runners[0], row.accepted])).toEqual([
    ['cargo test', true], ['pytest', true], ['No binding', false],
  ])
})

it('shows the relevant native runners when one variant has different bindings on different hosts', () => {
  const multiple = { ...tree, bindings: [...tree.bindings, { ...tree.bindings[0], profile_id: 'api' }] }
  expect(choices(multiple, [a, b])[0].runners).toEqual(['cargo test', 'pytest'])
  expect(choices(multiple, [a])[0].runners).toEqual(['cargo test'])
  expect(choices(multiple, [b])[0].runners).toEqual(['pytest'])
  expect(choices(multiple, [{ id: 'other', runners: ['pytest'] }])[0].runners).toEqual(['No matching target'])
})

it('applies target runner permissions to generic profiles before showing available runners', () => {
  const generic: Tree = { ...tree, profiles: [{ id: 'api', runner: 'pytest', targets: [] }] }
  const operator = { id: 'operator', runners: [] }
  expect(choices(generic, [operator, a])[1]).toMatchObject({ runners: ['Runner unavailable'], blocked: ['operator', 'a'] })
  expect(choices(generic, [operator, b])[1]).toMatchObject({ runners: ['pytest'], blocked: ['operator'] })
  expect(choices(tree, [{ ...b, runners: [] }])[1]).toMatchObject({ runners: ['Runner unavailable'], blocked: ['b'] })
  const ambiguous = { ...generic, bindings: [...generic.bindings, tree.bindings[1]] }
  expect(choices(ambiguous, [b])[1].runners).toEqual(['Ambiguous bindings'])
})

it('applies bulk selection only to visible variants and keeps cross-suite membership unique', async () => {
  const user = userEvent.setup()
  render(<Picker />)
  await user.selectOptions(screen.getByLabelText('Suite'), 'a')
  await user.click(screen.getByLabelText('Select all 2 visible variants'))
  expect(screen.getByRole('option', { name: 'Accounts · 2 of 2 variants selected' })).toBeTruthy()
  expect(screen.getByRole('option', { name: 'Access · 2 of 3 variants selected' })).toBeTruthy()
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

it('shows a linked selection and selects every match across pages without touching other suites', async () => {
  const user = userEvent.setup()
  const data: Tree = {
    ...tree,
    suites: Array.from({ length: 32 }, (_, i) => ({ id: String(i), title: 'Group ' + i, case_ids: [] })),
    cases: Array.from({ length: 640 }, (_, i) => ({ ...tree.cases[0], id: 'read' + i, suite_id: String(Math.floor(i / 20)) })),
  }
  render(<Picker data={data} initial={[{ case_id: 'read639', variant_id: 'owner' }]} />)
  expect(screen.getByLabelText<HTMLInputElement>('read639/owner').checked).toBe(true)
  expect(screen.getByText('1261–1280 of 1280')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Suite'), '0')
  expect(screen.getAllByRole('row')).toHaveLength(31)
  await user.click(screen.getByLabelText('Select all 40 matching variants'))
  expect(screen.getByText('41 of 1280 variants selected')).toBeTruthy()
  expect(screen.getByRole('option', { name: 'Group 0 · 40 of 40 variants selected' })).toBeTruthy()
  expect(screen.getByRole('option', { name: 'Group 31 · 1 of 40 variants selected' })).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Next tests' }))
  expect(screen.getByLabelText<HTMLInputElement>('read19/owner').checked).toBe(true)
  await user.click(screen.getByLabelText('Select all 40 matching variants'))
  await user.selectOptions(screen.getByLabelText('Suite'), '')
  await user.click(screen.getByLabelText('Selected only'))
  expect(screen.getByText('1 of 1280 variants selected')).toBeTruthy()
  expect(screen.getByLabelText<HTMLInputElement>('read639/owner').checked).toBe(true)
})
