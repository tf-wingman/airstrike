// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { Api } from '../../api'
import type { Target } from '../../generated'
import { Appearance } from '../../shell/appearance'
import { TargetDirectory } from './directory'

const id = '0194403d-3000-729d-8bc8-943947110798'
const target: Target = {
  id,
  name: 'Test project',
  source: '',
  description: '',
  source_revision: '',
  revision: 1,
  archived: false,
  access: 'viewer',
  created_at: '',
  updated_at: '',
}

function mount(admin: boolean, items: Target[]) {
  const runs = vi.fn().mockResolvedValue([])
  const api = {
    targets: vi.fn().mockResolvedValue(items),
    create: vi.fn().mockResolvedValue(target),
    target: () => ({ runs }),
  }
  render(
    <Appearance>
      <TargetDirectory
        session={{
          api: api as unknown as Api,
          me: { id: 'actor', name: 'Reviewer', admin },
          catalog: { roles: [] },
          signOut: vi.fn(),
        }}
      />
    </Appearance>,
  )
  return { ...api, runs }
}

afterEach(cleanup)

it('requests only the newest run summary for directory activity', async () => {
  const api = mount(false, [target])
  await screen.findByText('No runs')
  expect(api.runs).toHaveBeenCalledExactlyOnceWith({ limit: 1 }, expect.any(AbortSignal))
})

it('keeps the Target list separate from archived projects and hides creation for a non-admin', async () => {
  const user = userEvent.setup()
  mount(false, [
    target,
    {
      ...target,
      id: '0194403d-3000-729d-8bc8-943947110799',
      archived: true,
      name: 'Archived project',
    },
  ])
  expect((await screen.findByRole('link', { name: /Test project/ })).getAttribute('href')).toBe(
    '#/targets/' + id + '/overview',
  )
  expect(screen.queryByText('Archived project')).toBeNull()
  expect(screen.queryByText('New Target')).toBeNull()
  await user.selectOptions(screen.getByRole('combobox'), 'archived')
  expect(screen.getByText('Archived project')).toBeTruthy()
  expect(screen.queryByText('Test project')).toBeNull()
})

it('registers a project only after explicit form submission', async () => {
  const user = userEvent.setup()
  const api = mount(true, [])
  await user.click(await screen.findByRole('button', { name: 'New Target' }))
  expect(api.create).not.toHaveBeenCalled()
  await user.type(screen.getByLabelText('Target name'), 'Test project')
  await user.click(screen.getByRole('button', { name: 'Create Target' }))
  expect(api.create).toHaveBeenCalledWith({
    name: 'Test project',
    description: '',
    source: '',
    source_revision: '',
  })
  expect(location.hash).toBe('#/targets/' + id + '/overview')
})

it('reveals only the signed-in principal ID even without a Target', async () => {
  const user = userEvent.setup()
  mount(false, [])
  await screen.findByText('No Targets assigned')
  await user.click(screen.getByRole('button', { name: 'Account' }))
  await user.click(screen.getByRole('button', { name: 'Copy principal ID' }))
  expect(await navigator.clipboard.readText()).toBe('actor')
})
