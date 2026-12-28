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

export function availability(agent: Agent, discovery: Discovery) {
  const provider = discovery.data?.find((p) => p.provider === agent.provider)
  const model = provider?.models.find((m) => m.id === agent.model)
  const name = providerName[agent.provider]
  let problem: string | undefined
  if (discovery.error) problem = 'Refresh the model catalog to verify this selection.'
  else if (!discovery.data || discovery.loading) problem = 'Checking provider availability…'
  else if (!provider?.available)
    problem = provider?.message || name + ' is unavailable for this Target.'
  else if (!model) problem = name + ' does not offer ' + agent.model + '.'
  else if (agent.effort && !model.efforts.includes(agent.effort))
    problem = model.id + ' does not support the requested effort “' + agent.effort + '”.'
  return { provider, model, problem }
}

function ProviderSummary({ provider, catalog }: { provider: Provider; catalog?: ProviderCatalog }) {
  return (
    <details>
      <summary>
        <strong>{providerName[provider]}</strong>
        {' · '}
        <Status
          status={catalog?.available ? 'available' : 'unavailable'}
          label={catalog?.available ? catalog.models.length + ' models' : 'Unavailable'}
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

export function ProviderHealth({ discovery }: { discovery: Discovery }) {
  return (
    <>
      <div className="toolbar agents-providers">
        {discovery.data ? (
          providers.map((provider) => (
            <ProviderSummary
              key={provider}
              provider={provider}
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
