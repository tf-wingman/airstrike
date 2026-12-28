import { vi } from 'vitest'
import type { Run, Target } from '../../../generated'
import type { Workspace } from '../../../workspace'
import { summary } from './run'
export { sample, summary } from './run'

export function workspace(run: Run, overrides: Partial<Workspace> = {}): Workspace {
  const target: Target = {
    id: run.target_id,
    name: 'Fixture',
    source: run.plan.source,
    source_revision: run.plan.source_revision,
    description: '',
    revision: run.plan.revision,
    access: 'operator',
    archived: false,
    created_at: run.created_at,
    updated_at: run.created_at,
  }
  return {
    target,
    runs: [summary(run)],
    latestRun: run,
    snapshot: { target, definition: run.plan.definition },
    route: { targetId: target.id, page: 'runs', id: run.id },
    canWrite: true,
    stale: false,
    api: { logs: vi.fn().mockResolvedValue({ entries: [], next: 0, more: false }) },
    launch: vi.fn(),
    ask: vi.fn(),
    navigate: vi.fn(),
    notice: vi.fn(),
    refresh: vi.fn(),
    ...overrides,
  } as unknown as Workspace
}
