import { useEffect, useRef } from 'react'
import { RefreshCw } from 'lucide-react'
import type { Agent, Provider, ProviderCatalog } from '../../generated'
import { Button, Field, Notice, Status } from '../../ui'
import { useWorkspace } from '../../workspace'
import { preferredModel, providerName, type AgentManifest } from './definitions'
import { RevisionDiff, RevisionEditor } from './Revisions'
import { useRead } from './useRead'

const providers: Provider[] = ['codex', 'opencode']

export function useProviders() {
  const { api, target, stale } = useWorkspace()
  const previous = useRef(stale)
  const catalog = useRead(target.id, (signal) => api.models(signal))
  const { reload } = catalog
  useEffect(() => {
    if (previous.current && !stale) reload()
    previous.current = stale
  }, [reload, stale])
  return stale
    ? { ...catalog, error: 'Model availability is unverified while disconnected.' }
    : catalog
}

export type Discovery = ReturnType<typeof useProviders>

const blockers = {
  provider: 'Provider issue',
  model: 'Model missing',
  effort: 'Unsupported effort',
  stale: 'Unverified',
  loading: 'Checking',
}

export function availability(agent: Agent, discovery: Discovery) {
  const provider = discovery.data?.find((p) => p.provider === agent.provider)
  const model = provider?.models.find((m) => m.id === agent.model)
  const name = providerName[agent.provider]
  function blocked(reason: keyof typeof blockers, problem: string) {
    return { provider, model, problem, reason, label: blockers[reason] }
  }
  if (discovery.error)
    return blocked('stale', 'Refresh the model catalog to verify this selection.')
  if (!discovery.data || discovery.loading)
    return blocked('loading', 'Checking provider availability…')
  if (!provider?.available)
    return blocked('provider', provider?.message || name + ' is unavailable for this Target.')
  if (!model) return blocked('model', name + ' does not offer ' + agent.model + '.')
  if (agent.effort && !model.efforts.includes(agent.effort))
    return blocked(
      'effort',
      model.id + ' does not support the requested effort “' + agent.effort + '”.',
    )
  return { provider, model, problem: undefined, reason: undefined, label: 'Available' }
}

function ProviderSummary({
  provider,
  catalog,
  inUse,
  stale,
}: {
  provider: Provider
  catalog?: ProviderCatalog
  inUse: boolean
  stale: boolean
}) {
  const available = catalog?.available && catalog.models.length > 0
  let label = catalog?.available ? 'No models' : 'Unavailable'
  if (available)
    label = catalog.models.length + (catalog.models.length === 1 ? ' model' : ' models')
  else if (!inUse) label = 'Not in use'
  return (
    <details>
      <summary>
        <strong>{providerName[provider]}</strong>
        {' · '}
        <Status
          status={stale ? 'pending' : available ? 'available' : inUse ? 'unavailable' : 'unused'}
          label={stale ? 'Unverified' : label}
        />
      </summary>
      <div className="agents-compact">
        {catalog?.version && <span className="muted">Version {catalog.version}</span>}
        {catalog?.message && <span>{catalog.message}</span>}
        {!catalog && <span>No connection registered for this Target.</span>}
        {catalog?.available &&
          catalog.models.map((model) => (
            <div key={model.id}>
              <code>{model.id}</code>
              <div className="muted small-text">
                {model.efforts.join(' · ') || 'No reasoning choices reported'}
              </div>
            </div>
          ))}
      </div>
    </details>
  )
}

export function ProviderSetup({ provider }: { provider: Provider }) {
  const { target } = useWorkspace()
  return (
    <details className="agents-setup">
      <summary>Server setup</summary>
      Check the <code>[[targets]]</code> entry for <code>{target.id}</code> in the server
      configuration. Verify{' '}
      {provider === 'codex' ? (
        <>
          <code>codex_binary</code> and the Codex login authorized for this Target
        </>
      ) : (
        <>
          <code>opencode_endpoint</code> and <code>opencode_password_file</code>
        </>
      )}
      . After a configuration change, restart the server when jobs finish, then refresh models.
    </details>
  )
}

function ProviderIssue({
  discovery,
  provider,
  agents,
}: {
  discovery: Discovery
  provider: Provider
  agents: Agent[]
}) {
  const { canWrite } = useWorkspace()
  const blocked = agents.filter((agent) => availability(agent, discovery).problem)
  if (!blocked.length) return null
  const { reason, problem } = availability(blocked[0], discovery)
  return (
    <Notice tone="warning">
      <strong>
        {providerName[provider]} · {blocked.length} {blocked.length === 1 ? 'Agent' : 'Agents'}{' '}
        blocked.
      </strong>{' '}
      {reason === 'provider' ? (
        <>
          {problem}
          <ProviderSetup provider={provider} />
        </>
      ) : !discovery.data?.some((p) => p.available && p.models.length) ? (
        'No models were returned. Check the provider account, then refresh models.'
      ) : canWrite ? (
        'Edit the affected Agents to choose an available model and reasoning effort.'
      ) : (
        'Ask a Target operator to update the affected model settings.'
      )}
    </Notice>
  )
}

export function ProviderHealth({ discovery, agents }: { discovery: Discovery; agents: Agent[] }) {
  const active = (provider: Provider) =>
    agents.filter((a) => !a.disabled && a.provider === provider)
  return (
    <>
      <div className="toolbar agents-providers">
        {discovery.data ? (
          providers.map((provider) => (
            <ProviderSummary
              key={provider}
              provider={provider}
              inUse={active(provider).length > 0}
              stale={!!discovery.error}
              catalog={discovery.data?.find((p) => p.provider === provider)}
            />
          ))
        ) : (
          <span className="muted">
            {discovery.loading ? 'Checking providers…' : 'No provider data'}
          </span>
        )}
        <Button
          variant="quiet"
          small
          icon={RefreshCw}
          onClick={discovery.reload}
          busy={discovery.loading}
        >
          Refresh models
        </Button>
      </div>
      {discovery.error && (
        <Notice tone="warning">
          {discovery.error} {discovery.data && 'Showing the last catalog.'}
        </Notice>
      )}
      {discovery.data &&
        !discovery.error &&
        !discovery.loading &&
        providers.map((provider) => (
          <ProviderIssue
            key={provider}
            provider={provider}
            agents={active(provider)}
            discovery={discovery}
          />
        ))}
    </>
  )
}

function Preferences({
  agent,
  patch,
  discovery,
}: {
  agent: Agent
  patch: (change: Partial<Agent>) => void
  discovery: Discovery
}) {
  const { provider, model, problem } = availability(agent, discovery)
  const preferred = preferredModel[agent.provider]
  const models = provider?.models ?? []
  const missing = [...new Set([agent.model, preferred])].filter(
    (id) => !models.some((m) => m.id === id),
  )
  const efforts = model?.efforts ?? []
  const defaultEffort = model?.default_effort
  return (
    <>
      <div className="agents-columns">
        <Field label="Provider">
          <select
            value={agent.provider}
            onChange={(event) => {
              const provider = event.target.value as Provider
              patch({ provider, model: preferredModel[provider] })
            }}
          >
            {providers.map((id) => (
              <option key={id} value={id}>
                {providerName[id]}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Reasoning effort">
          <select value={agent.effort} onChange={(e) => patch({ effort: e.target.value })}>
            <option value="">Provider default{defaultEffort && ' · ' + defaultEffort}</option>
            {agent.effort && !efforts.includes(agent.effort) && (
              <option value={agent.effort}>
                {agent.effort} · {model ? 'unsupported' : 'unverified'}
              </option>
            )}
            {efforts.map((effort) => (
              <option key={effort} value={effort}>
                {effort}
              </option>
            ))}
          </select>
        </Field>
      </div>
      <Field
        label="Model"
        hint="Preferred model for new Agents is GPT-6.1 Sol with high reasoning effort."
      >
        <select value={agent.model} onChange={(event) => patch({ model: event.target.value })}>
          {missing.map((id) => (
            <option key={id} value={id}>
              {id} · {provider?.available ? 'unavailable' : 'unverified'}
            </option>
          ))}
          {models.map((entry) => (
            <option key={entry.id} value={entry.id}>
              {entry.id}
              {entry.name && entry.name !== entry.id && ' · ' + entry.name}
            </option>
          ))}
        </select>
      </Field>
      {problem && (
        <Notice tone="warning">
          {problem}{' '}
          <Button
            variant="quiet"
            icon={RefreshCw}
            small
            busy={discovery.loading}
            onClick={discovery.reload}
          >
            Refresh models
          </Button>
        </Notice>
      )}
    </>
  )
}

export function AgentEditor({
  initial,
  role,
  creating,
  previousThreads,
  discovery,
  onClose,
}: {
  initial: Agent
  role: AgentManifest
  creating: boolean
  previousThreads?: ReadonlyMap<string, unknown>
  discovery: Discovery
  onClose: () => void
}) {
  return (
    <RevisionEditor
      initial={initial}
      title={creating ? 'New Agent' : 'Edit Agent'}
      role={role}
      creating={creating}
      onClose={onClose}
    >
      {(agent, patch) => (
        <>
          {creating && previousThreads?.has(agent.key) && (
            <Notice tone="warning">
              This key has previous messages. Reusing it can resume an existing provider thread.
            </Notice>
          )}
          <Preferences agent={agent} patch={patch} discovery={discovery} />
          {!creating && agent.provider !== initial.provider && (
            <Notice tone="warning">
              Changing provider uses a separate thread. Earlier messages stay in Target history.
            </Notice>
          )}
          <Field label="Instructions" hint="Instructions cannot grant additional permissions.">
            <textarea
              rows={6}
              value={agent.instructions}
              onChange={(e) => patch({ instructions: e.target.value })}
            />
          </Field>
          {agent.instructions !== role.content && (
            <details>
              <summary>Compare with starter instructions</summary>
              <RevisionDiff before={role.content} after={agent.instructions} />
            </details>
          )}
          <label className="row agents-check">
            <input
              type="checkbox"
              checked={!agent.disabled}
              onChange={(e) => patch({ disabled: !e.target.checked })}
            />
            Enable this Agent for new work
          </label>
          {agent.disabled && (
            <Notice tone="warning">
              New turns are suspended and active requests may be revoked. Existing messages remain
              available.
            </Notice>
          )}
        </>
      )}
    </RevisionEditor>
  )
}
