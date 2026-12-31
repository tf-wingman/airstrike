import { vi } from 'vitest'
import type { PageProps } from '../types'

export function page(params: PageProps['params'] = {}): PageProps {
  return {
    product: {
      id: 'sample', name: 'Sample', source: '', tests: '', inputs: [], include: [], exclude: [], inspect_tests: false,
      targets: ['host'], notes: '', head: 'initial', source_revision: '', updated_at: '',
      budget: { max_cases: 10, max_agent_turns: 10, parallel: 1, timeout_secs: 600, runner_secs: 60, max_bytes: 4096 },
    },
    params, refreshKey: 0, refresh: vi.fn(), navigate: vi.fn(), setContext: vi.fn(),
  }
}
