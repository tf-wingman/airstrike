// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { HostEditor, ResourceEditor } from './inventory-editors'
import { newHost } from './records'

const hosts = ['alpha', 'beta'].map((key) => ({ ...newHost(), name: key, key }))
const state = {
  target: { archived: false },
  snapshot: { definition: { hosts, resources: [] } },
  bindings: [
    {
      key: 'runner',
      name: 'VM',
      transport: 'ssh',
      enabled: true,
      platform: 'linux',
      architecture: 'arm64',
    },
  ],
  isOwner: true,
  canWrite: true,
  revision: 2,
  saveDefinition: vi.fn(),
}
vi.mock('../../workspace', () => ({ useWorkspace: () => state }))

afterEach(cleanup)

it('maps a trusted profile and host attributes to a host without handling credentials', async () => {
  const user = userEvent.setup()
  const saved = vi.fn()
  render(<HostEditor onClose={vi.fn()} onSaved={saved} />)
  await user.type(screen.getByLabelText('Name'), 'Linux VM')
  await user.selectOptions(screen.getByLabelText('Execution profile'), 'runner')
  await user.click(screen.getByLabelText('Build'))
  await user.click(screen.getByRole('button', { name: 'Add capability' }))
  await user.type(screen.getByLabelText('Capabilities key 1'), 'shell')
  await user.type(screen.getByLabelText('Capabilities value 1'), 'bash')
  await user.click(screen.getByRole('button', { name: 'Add capacity' }))
  await user.type(screen.getByLabelText('Capacity key 1'), 'cores')
  await user.clear(screen.getByLabelText('Capacity value 1'))
  await user.type(screen.getByLabelText('Capacity value 1'), '4')
  await user.click(screen.getByRole('button', { name: 'Add host' }))
  expect(saved).toHaveBeenCalledWith({
    ...newHost(),
    name: 'Linux VM',
    key: 'linux-vm',
    build: true,
    transport: 'ssh',
    binding: 'runner',
    platform: 'linux',
    architecture: 'arm64',
    labels: { shell: 'bash' },
    capacity: { cores: 4 },
  })
})

it('preserves one capacity total while linking a second host', async () => {
  const user = userEvent.setup()
  const saved = vi.fn()
  render(<ResourceEditor host="alpha" onClose={vi.fn()} onSaved={saved} />)
  await user.type(screen.getByLabelText('Name'), 'Volume')
  await user.type(screen.getByLabelText('Kind'), 'disk')
  await user.type(screen.getByLabelText('Unit'), 'GiB')
  await user.clear(screen.getByLabelText('Total capacity'))
  await user.type(screen.getByLabelText('Total capacity'), '64')
  await user.click(screen.getByLabelText('beta'))
  await user.click(screen.getByRole('button', { name: 'Add resource' }))
  expect(saved).toHaveBeenCalledWith(
    expect.objectContaining({
      hosts: ['alpha', 'beta'],
      capacity: 64,
      unit: 'GiB',
    }),
  )
})
