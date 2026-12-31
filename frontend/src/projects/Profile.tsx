import { useEffect, useState, type FormEvent } from 'react'
import { api, message, useResource } from '../api'
import type { Profile as Account, ProfileProps, Stage } from '../types'
import { ThemeSelector } from './ThemeSelector'
import './profile.css'

const stages: [Stage, string][] = [
  ['understand', 'Understand the product'],
  ['inspect', 'Inspect existing tests'],
  ['scope', 'Decide scope and methods'],
  ['describe', 'Describe cases'],
  ['implement', 'Implement tests'],
  ['maintain', 'Analyze results and propose maintenance'],
]

type WorkflowProps = Pick<ProfileProps, 'setContext'> & { initial: Account['workflow'] }

function Workflow({ initial, setContext }: WorkflowProps) {
  const [saved, setSaved] = useState(initial)
  const [workflow, setWorkflow] = useState(initial)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const changed = stages.filter(([stage]) => saved[stage] !== workflow[stage])
  const dirty = changed.length > 0

  useEffect(() => setContext({ dirty }), [dirty, setContext])

  function edit(value: Account['workflow']) {
    setWorkflow(value)
    setError('')
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!dirty || saving) return
    setSaving(true)
    setError('')
    try {
      const updates = Object.fromEntries(changed.map(([stage]) => [stage, workflow[stage]]))
      const result = await api.patch<Account>('/api/profile', { workflow: updates })
      setSaved(result.workflow)
      setWorkflow(result.workflow)
    } catch (cause) {
      setError(message(cause))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className="stack" aria-labelledby="workflow" onSubmit={save}>
      <div>
        <h2 id="workflow">Workflow</h2>
        <p className="muted">
          <strong>Automatic</strong> starts a stage when its inputs are ready.
          Choose <strong>Wait for me</strong> to review and approve the inputs first.
        </p>
      </div>
      <div>
        {stages.map(([stage, title]) => (
          <div key={stage} className="profile-stage" role="radiogroup" aria-label={title}>
            <span>{title}</span>
            {[true, false].map(automatic => (
              <label key={String(automatic)}>
                <input
                  type="radio"
                  name={stage}
                  checked={workflow[stage] === automatic}
                  disabled={saving}
                  onChange={() => edit({ ...workflow, [stage]: automatic })}
                />
                {automatic ? 'Automatic' : 'Wait for me'}
              </label>
            ))}
          </div>
        ))}
      </div>
      <p className="muted">These settings apply across products. Test runs and release acceptance have separate controls.</p>
      {error && <p className="error" role="alert">Workflow not saved. {error}</p>}
      <div className="actions">
        <button className="primary" disabled={!dirty || saving}>{saving ? 'Saving…' : 'Save workflow'}</button>
        {dirty && <button type="button" disabled={saving} onClick={() => edit(saved)}>Discard changes</button>}
        <span role="status" className="muted">
          {dirty ? 'Unsaved changes' : saved !== initial && 'Workflow saved'}
        </span>
      </div>
    </form>
  )
}

export function Profile({ theme, setTheme, setContext }: ProfileProps) {
  const profile = useResource<Account>('/api/profile')

  return (
    <div className="page profile-page">
      <header className="page-header">
        <div>
          <h1>My Profile</h1>
          {profile.data && <p className="muted">{profile.data.user}</p>}
        </div>
      </header>
      {profile.loading && <p role="status">Loading profile…</p>}
      {profile.error && (
        <div className="error row" role="alert">
          <span>Profile unavailable. {profile.error}</span>
          <button onClick={profile.reload}>Retry</button>
        </div>
      )}
      {profile.data && <Workflow initial={profile.data.workflow} setContext={setContext} />}
      <ThemeSelector theme={theme} setTheme={setTheme} />
    </div>
  )
}
