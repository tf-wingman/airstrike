import type { Product } from '../../types'
import type { Workflow } from '../Workflow'

export const product: Product = {
  id: 'docs', name: 'Documents', source: '/src/documents', tests: '/tests/documents',
  inspect_tests: false, targets: [], inputs: [], notes: '', include: [], exclude: [],
  budget: { max_agent_turns: 5, max_cases: 3, parallel: 2, timeout_secs: 60, runner_secs: 30, max_bytes: 1024 },
  source_revision: 'source-head', head: 'new-head', updated_at: '2026-01-03T10:00:00Z',
}

export const flow: Workflow = {
  id: 'first', instruction: 'Review limits', status: 'waiting', source_revision: 'source-saved',
  base: 'base', head: 'saved', turns: 2, budget: product.budget, settings: { ...product, targets: ['previous'] },
  created_at: '2026-01-01T10:00:00Z', updated_at: '2026-01-01T11:00:00Z',
  stages: [{
    id: 'assignment', stage: 'scope', attempt: 1, status: 'waiting', instruction: '', run_id: null,
    completed: 0, total: 3, base: 'base', revision: '', message: 'Review product inputs.',
    gaps: [], active_turns: [], spent: 0, allowance: 0,
  }],
}
