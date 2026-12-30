import type {
  Assessment,
  Binding,
  Calibration,
  Catalog,
  ChangeMembership,
  Control,
  CreateTarget,
  Definition,
  EventPage,
  Incident,
  IncidentAction,
  JudgeReference,
  LaunchScope,
  LogPage,
  MatrixDraftPage,
  MatrixPage,
  MatrixPageRequest,
  MatrixProductPreview,
  MatrixProductRequest,
  Me,
  Member,
  Message,
  Plan,
  ProbeRequest,
  ProbeResult,
  ProductCaseQuery,
  ProductCasePage,
  ProviderCatalog,
  ReferenceInput,
  Revision,
  Run,
  RunSummary,
  SaveDefinition,
  SaveMatrixCells,
  SendMessage,
  StartRun,
  Target,
  TargetDetail,
  UpdateTarget,
} from './generated'
import { ApiError, Connection } from './connection'
import { uuid } from './routes'

export { ApiError }

type Cursor = { after?: number; limit?: number }
type RunQuery = { limit: number; before?: string }
type LogQuery = Cursor & { job_id?: string; attempt_id?: string }
type EventQuery = (Cursor & { wait_ms?: number }) | { tail: true }

function query(options: Record<string, string | number | boolean | undefined>) {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(options)) {
    if (value !== undefined) params.set(key, String(value))
  }
  return params.size ? '?' + params.toString() : ''
}

function segment(id: string) {
  if (!/^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$/.test(id)) {
    throw new ApiError('Invalid record identifier.', 'invalid_id')
  }
  return id
}

export class Api extends Connection {
  me(signal?: AbortSignal) {
    return this.request<Me>('/me', { signal })
  }

  catalog(signal?: AbortSignal) {
    return this.request<Catalog>('/catalog', { signal })
  }

  targets(signal?: AbortSignal) {
    return this.request<Target[]>('/targets', { signal })
  }

  create(data: CreateTarget, signal?: AbortSignal) {
    return this.request<Target>('/targets', { method: 'POST', data, signal })
  }

  target(id: string, signal?: AbortSignal) {
    return new TargetApi(this, id, signal)
  }
}

export class TargetApi {
  readonly #connection: Connection
  readonly #prefix: string
  readonly #scope?: AbortSignal

  constructor(connection: Connection, id: string, scope?: AbortSignal) {
    if (!uuid.test(id)) throw new ApiError('Invalid Target identifier.', 'invalid_target')
    this.#connection = connection
    this.#prefix = '/targets/' + id
    this.#scope = scope
  }

  #request<T>(path: string, config: NonNullable<Parameters<Connection['request']>[1]>) {
    const { signal } = config
    const combined =
      signal && this.#scope ? AbortSignal.any([this.#scope, signal]) : (this.#scope ?? signal)
    return this.#connection.request<T>(this.#prefix + path, { ...config, signal: combined })
  }

  detail(signal?: AbortSignal) {
    return this.#request<TargetDetail>('', { signal })
  }

  update(data: UpdateTarget, signal?: AbortSignal) {
    return this.#request<Target>('', { method: 'PATCH', data, signal })
  }

  save(data: SaveDefinition, signal?: AbortSignal) {
    return this.#request<TargetDetail>('/definition', { method: 'PUT', data, signal })
  }

  matrixPage(data: MatrixPageRequest, signal?: AbortSignal) {
    return this.#request<MatrixPage>('/matrix/page', {
      method: 'POST',
      data,
      signal,
      readOnly: true,
    })
  }

  productCases(data: ProductCaseQuery, signal?: AbortSignal) {
    return this.#request<ProductCasePage>('/matrix/cases', {
      method: 'POST',
      data,
      signal,
      readOnly: true,
    })
  }

  previewMatrix(data: MatrixDraftPage, signal?: AbortSignal) {
    return this.#request<MatrixPage>('/matrix/preview', {
      method: 'POST',
      data,
      signal,
      readOnly: true,
    })
  }

  previewProduct(data: MatrixProductRequest, signal?: AbortSignal) {
    return this.#request<MatrixProductPreview>('/matrix/generate', {
      method: 'POST',
      data,
      signal,
      readOnly: true,
    })
  }

  saveMatrixCells(data: SaveMatrixCells, signal?: AbortSignal) {
    return this.#request<TargetDetail>('/matrix/cells', { method: 'POST', data, signal })
  }

  revisions(signal?: AbortSignal) {
    return this.#request<Revision[]>('/revisions', { signal })
  }

  revision(number: number, signal?: AbortSignal) {
    return this.#request<Definition>('/revisions/' + segment(String(number)), { signal })
  }

  members(signal?: AbortSignal) {
    return this.#request<Member[]>('/members', { signal })
  }

  changeMembership(id: string, data: ChangeMembership, signal?: AbortSignal) {
    return this.#request<Member[]>('/members/' + segment(id), { method: 'PUT', data, signal })
  }

  bindings(signal?: AbortSignal) {
    return this.#request<Binding[]>('/bindings', { signal })
  }

  probe(data: ProbeRequest, signal?: AbortSignal) {
    return this.#request<ProbeResult>('/probe', { method: 'POST', data, signal })
  }

  preview(data: LaunchScope, signal?: AbortSignal) {
    return this.#request<Plan>('/preview', { method: 'POST', data, signal, readOnly: true })
  }

  start(data: StartRun, signal?: AbortSignal) {
    return this.#request<Run>('/runs', { method: 'POST', data, signal })
  }

  runs(options: RunQuery, signal?: AbortSignal) {
    return this.#request<RunSummary[]>('/runs' + query(options), { signal })
  }

  openRuns(signal?: AbortSignal) {
    return this.#request<RunSummary[]>('/runs?open=true', { signal })
  }

  runSummary(id: string, signal?: AbortSignal) {
    return this.#request<RunSummary>('/runs/' + segment(id) + '/summary', { signal })
  }

  run(id: string, signal?: AbortSignal) {
    return this.#request<Run>('/runs/' + segment(id), { signal })
  }

  control(id: string, data: Control, signal?: AbortSignal) {
    return this.#request<Run>(`/runs/${segment(id)}/control`, { method: 'POST', data, signal })
  }

  logs(id: string, options: LogQuery, signal?: AbortSignal) {
    return this.#request<LogPage>(`/runs/${segment(id)}/logs` + query(options), { signal })
  }

  report(id: string, format: 'text' | 'html' | 'json', signal?: AbortSignal) {
    return this.#request<string>(`/runs/${segment(id)}/report` + query({ format }), {
      signal,
      format: 'text',
    })
  }

  artifact(id: string, artifactId: string, signal?: AbortSignal) {
    return this.#request<Blob>(`/runs/${segment(id)}/artifacts/${segment(artifactId)}`, {
      signal,
      format: 'blob',
    })
  }

  replay(id: string, signal?: AbortSignal) {
    return this.#request<Assessment>(`/runs/${segment(id)}/replay`, {
      method: 'POST',
      signal,
      readOnly: true,
    })
  }

  calibration(id: string, signal?: AbortSignal) {
    return this.#request<Calibration>(`/runs/${segment(id)}/calibration`, { signal })
  }

  referenceHistory(id: string, key: string, trial_id: string, signal?: AbortSignal) {
    return this.#request<JudgeReference[]>(
      `/runs/${segment(id)}/calibration/history` + query({ key, trial_id }),
      { signal },
    )
  }

  recordReference(id: string, data: ReferenceInput, signal?: AbortSignal) {
    return this.#request<JudgeReference>(`/runs/${segment(id)}/calibration`, {
      method: 'POST',
      data,
      signal,
    })
  }

  events(options: EventQuery, signal?: AbortSignal) {
    return this.#request<EventPage>('/events' + query(options), { signal })
  }

  incidents(signal?: AbortSignal) {
    return this.#request<Incident[]>('/incidents', { signal })
  }

  incident(id: string, data: IncidentAction, signal?: AbortSignal) {
    return this.#request<Incident>(`/incidents/${segment(id)}`, { method: 'POST', data, signal })
  }

  models(signal?: AbortSignal) {
    return this.#request<ProviderCatalog[]>('/models', { signal })
  }

  messages(agent?: string, signal?: AbortSignal) {
    return this.#request<Message[]>('/messages' + query({ agent }), { signal })
  }

  sendMessage(data: SendMessage, signal?: AbortSignal) {
    return this.#request<Message>('/messages', { method: 'POST', data, signal })
  }

  interrupt(agent: string, signal?: AbortSignal) {
    return this.#request<void>(`/agents/${segment(agent)}/interrupt`, { method: 'POST', signal })
  }
}
