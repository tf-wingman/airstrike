import { expect, type Page } from '@playwright/test'
import { sample, summary } from '../src/features/execution/tests/run'
import type { Catalog, CreateTarget, Definition, Plan, Run, Target } from '../src/generated'

export const first = '0194403d-3000-729d-8bc8-943947110798'
export const second = '0194403d-3000-729d-8bc8-943947110ae3'
export const principal = '0194403d-3000-729d-8bc8-943947110abc'
const instant = new Date().toISOString()

function target(id: string, name: string): Target {
  return {
    id,
    name,
    access: id === first ? 'owner' : 'viewer',
    description: id === first ? 'Document storage and request checks' : 'Reader access checks',
    source: 'workspace',
    source_revision: 'c283ab2',
    revision: 1,
    created_at: instant,
    updated_at: instant,
    archived: false,
  }
}

function definition(): Definition {
  const items = sample().plan.definition
  items.hosts.push({
    key: 'lab',
    name: 'Local runner',
    test: true,
    build: false,
    disabled: false,
    binding: 'local',
    transport: 'local',
    platform: 'linux',
    architecture: 'x86_64',
    labels: {},
    capacity: { cpu: 4 },
    parallelism: 2,
    notes: '',
  })
  items.campaigns.push({
    key: 'smoke',
    name: 'Reader workflow',
    description: 'Core requests',
    retired: false,
    cases: ['request'],
    behaviors: [],
    when: {},
    policy: 'exhaustive',
  })
  items.dimensions.push({ key: 'os', name: 'Operating system', values: ['test'] })
  items.agents.push({
    key: 'coordinator',
    name: 'Coordinator',
    role: 'coordinator',
    model: 'fixture',
    provider: 'codex',
    effort: 'high',
    disabled: false,
    instructions: '',
  })
  return items
}

const catalog: Catalog = {
  roles: [
    {
      key: 'executor',
      name: 'Test Executor',
      kind: 'core',
      description: 'Schedule work',
      ownership: 'core',
      caller: '',
      content: '',
      digest: 'executor-v1',
    },
    {
      key: 'coordinator',
      name: 'Coordinator',
      kind: 'agent',
      description: 'Review Target changes',
      ownership: 'agent',
      caller: '',
      content: '',
      digest: 'agent-v1',
    },
    {
      key: 'text',
      name: 'Text renderer',
      kind: 'renderer',
      description: 'Render summaries',
      ownership: 'default',
      caller: 'executor',
      content: '{}',
      digest: 'text-v1',
    },
  ],
}

export async function service(
  page: Page,
  older: Run[] = [],
  preview: (plan: Plan) => Plan = (plan) => plan,
  configure?: (definition: Definition) => void,
) {
  const targets = [target(first, 'Document service'), target(second, 'Reader')]
  let current = definition()
  configure?.(current)
  const latest = sample('first-run')
  latest.target_id = latest.plan.target_id = first
  latest.plan.definition = current
  latest.plan.source_revision = targets[0].source_revision
  const runs = [latest, ...older]
  let reviewed: Plan | undefined
  const requests: Array<{ method: string; path: string; data: unknown; query: URLSearchParams }> =
    []
  const failures: string[] = []
  page.on('pageerror', (error) => failures.push(error.message))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const path = url.pathname.replace('/api/v1', '')
    const method = request.method()
    const data = request.postDataJSON()
    requests.push({ path, method, data, query: url.searchParams })
    const json = (value: unknown) => route.fulfill({ json: value })
    if (request.headers().authorization !== 'Bearer browser-fixture') {
      failures.push('Missing bearer header')
      return route.fulfill({ status: 401 })
    }
    if (method !== 'GET' && !request.headers()['idempotency-key'])
      failures.push('Missing request key')
    if (path === '/me') return json({ id: principal, name: 'Test operator', admin: true })
    if (path === '/catalog') return json(catalog)
    if (path === '/targets' && method === 'POST') {
      const item = {
        ...target('0194403d-3000-729d-8bc8-943947110abc', ''),
        ...(data as CreateTarget),
        access: 'owner' as const,
      }
      targets.push(item)
      return json(item)
    }
    if (path === '/targets') return json(targets)
    const project = targets.find((t) => path.startsWith('/targets/' + t.id))
    if (!project) return route.fulfill({ status: 404 })
    const endpoint = path.slice(('/targets/' + project.id).length)
    const items =
      project.id === first ? current : { ...definition(), cases: [], campaigns: [], hosts: [] }
    const projectRuns = project.id === first ? runs : []
    if (!endpoint) return json({ target: project, definition: items })
    if (configure && project.id === first && endpoint === '/definition' && method === 'PUT') {
      if (data.revision !== project.revision) return route.fulfill({ status: 409 })
      current = data.definition
      project.revision++
      return json({ target: project, definition: current })
    }
    if (endpoint === '/events') return json({ entries: [], next: 0, more: false })
    if (endpoint === '/bindings')
      return json([
        {
          key: 'local',
          name: 'Local',
          transport: 'local',
          enabled: true,
          commands: [],
          browser: false,
          sandbox: false,
          origins: [],
          platform: 'linux',
          architecture: 'x86_64',
        },
      ])
    if (endpoint === '/preview') {
      reviewed = preview({
        ...latest.plan,
        revision: project.revision,
        target_id: project.id,
        definition: items,
        scope: data,
        digest: 'reviewed-plan',
      })
      return json(reviewed)
    }
    if (endpoint === '/runs' && method === 'POST') {
      if (
        !reviewed ||
        reviewed.digest !== data.digest ||
        JSON.stringify(reviewed.scope) !== JSON.stringify(data.scope)
      ) {
        failures.push('Start did not match the reviewed plan')
        return route.fulfill({ status: 409 })
      }
      const accepted = {
        ...latest,
        id: 'new-run',
        plan: reviewed,
      }
      runs.unshift(accepted)
      return json(accepted)
    }
    if (endpoint === '/runs') {
      if (url.searchParams.get('open') === 'true')
        return json(projectRuns.filter((run) => !run.finished_at).map(summary))
      const limit = Number(url.searchParams.get('limit'))
      const before = url.searchParams.get('before')
      const start = before ? projectRuns.findIndex((run) => run.id === before) + 1 : 0
      if (limit < 1 || limit > 200 || (before && !start)) {
        failures.push('Expected a bounded request and a known run cursor.')
        return route.fulfill({ status: 400 })
      }
      return json(projectRuns.slice(start, start + limit).map(summary))
    }
    if (endpoint.endsWith('/summary')) {
      const run = projectRuns.find((item) => endpoint === '/runs/' + item.id + '/summary')
      return run ? json(summary(run)) : route.fulfill({ status: 404 })
    }
    if (endpoint.endsWith('/logs'))
      return json({
        entries: [
          {
            sequence: 1,
            run_id: 'first-run',
            job_id: 'job',
            attempt_id: 'attempt',
            level: 'info',
            source: 'stdout',
            step_key: 'invoke',
            message: '<script>inert()</script>',
            observed_at: instant,
          },
        ],
        next: 1,
        more: false,
      })
    if (endpoint.startsWith('/runs/'))
      return json(projectRuns.find((run) => endpoint === '/runs/' + run.id))
    if (endpoint === '/members')
      return json([{ id: principal, name: 'Test operator', access: 'owner' }])
    if (endpoint === '/models')
      return json([
        { provider: 'codex', available: false, models: [], version: '', message: 'Offline' },
      ])
    if (endpoint === '/revisions/1') return json(items)
    if (endpoint === '/revisions')
      return json([
        {
          revision: 1,
          reason: 'Create Target',
          actor: 'Test operator',
          created_at: instant,
          digest: 'revision-one',
        },
      ])
    if (['/messages', '/incidents'].includes(endpoint)) return json([])
    failures.push('Unexpected request ' + method + ' ' + path)
    return route.fulfill({ status: 400 })
  })
  return { failures, requests }
}

export async function login(page: Page) {
  await page.goto('/')
  await page.getByLabel('Access token').fill('browser-fixture')
  await page.getByRole('button', { name: 'Open workspace' }).click()
  await page.getByRole('link', { name: /Document service/ }).click()
  await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible()
}
