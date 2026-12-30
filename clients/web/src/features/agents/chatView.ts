import type { Catalog, ChatView, Definition, ProgramKind, Run, TargetDetail } from '../../generated'
import { pages, uuid, type Page, type TargetRoute } from '../../routes'
import { shortId } from '../../ui/format'
import { readCaseLink } from '../matrix/case-link'
import { matrixSelection } from '../matrix/chatSelection'
import { productCell, readLink, resolveCell, resolveMatrix } from '../matrix/links'
import { agentManifest } from './definitions'

const roles: Record<ProgramKind, string> = {
  collector: 'result_collector',
  parser: 'result_parser',
  renderer: 'report_renderer',
  recovery: 'recovery_procedure',
}

function runView(view: ChatView, runId: string, jobId?: string): ChatView {
  if (!uuid.test(runId)) return view
  if (jobId && uuid.test(jobId))
    return { ...view, kind: 'job', key: jobId, run_id: runId, job_id: jobId }
  return { ...view, kind: 'run', key: runId, run_id: runId }
}

// Resolve the same saved records as the workspace. Never copy an entire route,
// query, form, DOM description, model instruction or log into a chat request.
export function pageView(
  route: TargetRoute,
  { target, definition }: TargetDetail,
  latestRun?: Run | null,
  catalog?: Catalog,
): ChatView {
  const { id, sub, page } = route
  const view: ChatView = {
    target_id: target.id,
    revision: target.revision,
    page,
    kind: '',
    key: '',
    config: {},
    column: '',
    dirty: false,
  }
  if (route.targetId !== target.id) return view
  const run =
    latestRun?.target_id === target.id && latestRun.plan.target_id === target.id
      ? latestRun
      : undefined

  function control(kind: string, entry?: { key: string; disabled: boolean }) {
    return entry ? { ...view, kind, key: entry.key, enabled: !entry.disabled } : view
  }
  switch (page) {
    case 'hosts':
      if (id === '~resource')
        return control(
          'resource',
          definition.resources.find((r) => r.key === sub),
        )
      return sub
        ? view
        : control(
            'host',
            definition.hosts.find((h) => h.key === id),
          )
    case 'agents': {
      const agent = definition.agents.find((a) => a.key === id)
      if (sub || (catalog && !catalog.roles.some((r) => agentManifest(r) && r.key === agent?.role)))
        break
      return control('agent', agent)
    }
    case 'campaigns': {
      const campaign = !sub && definition.campaigns.find((c) => c.key === id)
      if (campaign)
        return { ...view, kind: 'campaign', key: campaign.key, enabled: !campaign.retired }
      break
    }
    case 'programs': {
      const role = catalog?.roles.find((r) => r.ownership !== 'agent' && r.key === id)
      if (catalog && !role) break
      if (!sub && role) return { ...view, kind: 'program_role', key: role.key }
      const program = definition.programs.find((p) => p.key === sub)
      if (program && (role ? role.kind === program.kind : roles[program.kind] === id))
        return { ...view, kind: 'program', key: program.key, enabled: program.active }
      break
    }
    case 'cases': {
      if (!id || id === '~new') break
      if (!sub)
        return control(
          'case',
          definition.cases.find((c) => c.key === id),
        )
      const link = readCaseLink(sub)
      if (!link?.run || !uuid.test(link.run)) break
      // Never substitute a working case for historical evidence.
      if (link.run !== run?.id || !run.plan.definition.cases.some((c) => c.key === id))
        return runView(view, link.run)
      const assignment = run.plan.assignments.find(
        (a) => a.case === id && (!link.assignment || a.key === link.assignment),
      )
      const job = assignment && run.jobs.find((j) => j.assignment_key === assignment.key)
      return { ...runView(view, run.id, job?.id), kind: 'case', key: id }
    }
    case 'matrix': {
      const implicit =
        !id && !sub && definition.matrices?.length && run?.plan.revision === target.revision
      const frozen = implicit || (id && run?.id === id) ? run : undefined
      if (id && !frozen) return runView(view, id)
      if (frozen && !uuid.test(frozen.id)) return view
      const base = frozen ? runView(view, frozen.id) : view
      const link = readLink(sub)
      if (!link || link.scope || link.selection?.view || sub === '@rules') return base
      const saved = frozen?.plan.definition ?? definition
      const matrix = resolveMatrix(saved, link.matrix, link.selection, frozen)
      if (!matrix) return base
      if (matrix.product && link.selection) {
        const selected = productCell(saved, matrix, link.selection)
        if (selected)
          return {
            ...base,
            kind: 'cell',
            key: matrix.key,
            column: selected.column,
            config: selected.config,
            from: selected.intent,
          }
      }
      const cell = link.selection && resolveCell(saved, matrix, link.selection)
      return cell
        ? matrixSelection(base, matrix, cell.index, cell.column)
        : { ...base, kind: 'matrix', key: matrix.key }
    }
    case 'runs':
      if (id) {
        const job = id === run?.id ? run.jobs.find((j) => j.id === sub)?.id : sub
        return runView(view, id, job)
      }
      break
    case 'results': {
      // The second ID is a comparison run, never a job ID.
      const selected = id ?? run?.id
      if (selected) return runView(view, selected)
      break
    }
    case 'incidents':
      if (id && uuid.test(id)) return { ...view, kind: 'incident', key: id }
      break
    case 'settings':
      if (id === 'revisions' && sub && /^[1-9]\d*$/.test(sub) && Number(sub) <= target.revision)
        return { ...view, kind: 'revision', key: sub }
      return {
        ...view,
        kind: 'settings',
        key: id && ['access', 'definition', 'revisions'].includes(id) ? id : 'general',
      }
  }
  return view
}

export function describeView(
  view: ChatView,
  definition: Definition,
): { title: string; detail: string } {
  const { key, kind, run_id: run, job_id: job } = view
  const page = Object.hasOwn(pages, view.page) ? pages[view.page as Page] : 'Targets'
  const evidence = [run && 'Run ' + shortId(run), job && 'Job ' + shortId(job)]
    .filter(Boolean)
    .join(' · ')
  const name = (items?: { key: string; name: string }[], id = key) =>
    items?.find((item) => item.key === id)?.name || id
  if (kind === 'matrix' || kind === 'row' || kind === 'cell') {
    const matrix = definition.matrices?.find((m) => m.key === key)
    const title = matrix?.name || key
    if (kind === 'matrix') return { title, detail: evidence || page }
    const [group, column] = view.column.split(':')
    const label =
      kind === 'row'
        ? 'Row'
        : name(group === 'action' ? definition.actions : definition.behaviors, column)
    const axes = matrix && !run ? matrix.dimensions : Object.keys(view.config)
    const row = axes
      .map((axis) => name(definition.dimensions, axis) + '=' + view.config[axis])
      .join(' · ')
    return {
      title: title + ' · ' + label,
      detail: [row || 'Default', evidence].filter(Boolean).join(' · '),
    }
  }
  switch (kind) {
    case 'run':
    case 'job':
      return { title: page, detail: evidence }
    case 'result':
      return { title: 'Result ' + shortId(key), detail: evidence }
    case 'incident':
      return { title: 'Incident ' + shortId(key), detail: evidence || page }
    case 'settings':
      return { title: page, detail: key.charAt(0).toUpperCase() + key.slice(1) }
    case 'revision':
      return { title: page, detail: 'Revision ' + key }
    case 'program_role':
      return { title: key.replaceAll('_', ' '), detail: 'Built-in Program' }
  }
  const entries = {
    host: definition.hosts,
    resource: definition.resources,
    case: definition.cases,
    agent: definition.agents,
    campaign: definition.campaigns,
    program: definition.programs,
  }
  if (Object.hasOwn(entries, kind))
    return {
      title: name(entries[kind as keyof typeof entries]),
      detail: evidence || page + ' · ' + key,
    }
  return { title: page, detail: evidence || 'Revision ' + view.revision }
}
