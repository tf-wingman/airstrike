import { vi } from 'vitest'
import type { TargetApi } from '../../api'
import type { Definition, Target } from '../../generated'
import type { Workspace } from '../../workspace'

export function fixture(overrides: Partial<Target> = {}): Workspace {
  const target: Target = {
    id: '0194403d-3000-729d-8bc8-943947110798',
    name: 'Example',
    revision: 3,
    archived: false,
    access: 'owner',
    source: 'example',
    source_revision: 'v3',
    description: 'Test project',
    created_at: '2026-03-14T12:00:00Z',
    updated_at: '2026-03-15T12:00:00Z',
    ...overrides,
  }
  const definition: Definition = {
    hosts: [],
    resources: [],
    dimensions: [],
    exclusions: [],
    actions: [],
    behaviors: [],
    cases: [],
    campaigns: [],
    programs: [],
    agents: [
      {
        key: 'lead',
        name: 'Coordinator',
        role: 'coordinator',
        provider: 'codex',
        model: 'selected',
        effort: 'high',
        instructions: '',
        disabled: false,
      },
    ],
  }
  return {
    target,
    revision: target.revision,
    snapshot: { target, definition },
    catalog: { roles: [] },
    me: { id: '0194403d-3000-729d-8bc8-943947110799', name: 'Tester', admin: false },
    canWrite: !target.archived && target.access !== 'viewer',
    isOwner: target.access === 'owner',
    stale: false,
    eventTick: 0,
    runs: [],
    openRuns: [],
    hasOlderRuns: false,
    loadOlderRuns: vi.fn(),
    loadingOlder: false,
    olderError: '',
    latestRun: null,
    bindings: [],
    route: { targetId: target.id, page: 'settings' },
    api: { update: vi.fn().mockResolvedValue(target) } as unknown as TargetApi,
    navigate: vi.fn(),
    refresh: vi.fn(),
    watchReferences: vi.fn(),
    notice: vi.fn(),
    saveDefinition: vi.fn(),
    launch: vi.fn(),
    ask: vi.fn(),
    chatContext: '',
    clearChatContext: vi.fn(),
  }
}
