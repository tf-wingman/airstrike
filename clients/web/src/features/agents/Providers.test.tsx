// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { AgentEditor, availability, type Discovery } from './Providers'
import { newAgent } from './definitions'

const role = {
  key: 'discovery',
  name: 'Discovery Agent',
  ownership: 'agent',
  kind: 'agent',
  description: '',
  caller: 'Coordinator',
  content: 'Discover',
  digest: '',
} as const
const agent = newAgent(role, [])
const discovery: Discovery = {
  data: [
    {
      provider: 'codex',
      available: true,
      message: '',
      version: 'test',
      models: [{ id: agent.model, name: 'Test model', efforts: ['low'], default_effort: 'low' }],
    },
    {
      provider: 'opencode',
      available: true,
      message: '',
      version: 'test',
      models: [
        {
          id: 'vendor/example',
          name: 'Example',
          efforts: ['economy', 'thorough'],
          default_effort: null,
        },
      ],
    },
  ],
  loading: false,
  error: undefined,
  reload: vi.fn(),
}
const saveDefinition = vi.fn()
const notice = vi.fn()
vi.mock('../../workspace', () => ({
  useWorkspace: () => ({
    snapshot: { definition: { programs: [], agents: [agent] } },
    canWrite: true,
    revision: 3,
    saveDefinition,
    notice,
  }),
}))
afterEach(cleanup)

it('reports unavailable or unsupported preferences without a silent fallback', () => {
  expect(availability(agent, discovery).problem).toContain('high')
  expect(availability({ ...agent, model: 'other' }, discovery).problem).toContain('other')
  expect(availability({ ...agent, effort: '' }, discovery).problem).toBeUndefined()
  expect(availability(agent, { ...discovery, error: 'stale' }).problem).toContain('Refresh')
})

it('requires explicit selection of a native provider model and effort', async () => {
  const user = userEvent.setup()
  render(
    <AgentEditor
      role={role}
      initial={agent}
      discovery={discovery}
      creating={false}
      onClose={vi.fn()}
    />,
  )
  expect(screen.getByDisplayValue('high · unsupported')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Provider'), 'opencode')
  expect(screen.getByDisplayValue('openai/gpt-6.1-sol · unavailable')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Model'), 'vendor/example')
  expect(screen.getByDisplayValue('high · unsupported')).toBeTruthy()
  await user.selectOptions(screen.getByLabelText('Reasoning effort'), 'thorough')
  await user.click(screen.getByRole('checkbox'))
  await user.click(screen.getByRole('button', { name: 'Save changes' }))
  expect(saveDefinition).toHaveBeenCalledWith(
    {
      programs: [],
      agents: [
        {
          ...agent,
          provider: 'opencode',
          model: 'vendor/example',
          effort: 'thorough',
          disabled: true,
        },
      ],
    },
    expect.stringContaining(agent.key),
    3,
  )
  expect(notice).toHaveBeenCalledWith('Saved Agent ' + agent.key + '.')
})
