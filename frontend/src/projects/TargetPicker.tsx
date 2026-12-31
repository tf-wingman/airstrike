import { useResource } from '../api'
import type { Target } from '../types'
import './targets.css'

interface TargetPickerProps {
  selected: string[]
  onChange: (ids: string[]) => void
}

export function TargetPicker({ selected, onChange }: TargetPickerProps) {
  const { data, loading, error, reload } = useResource<Target[]>('/api/targets')
  const missing = data ? selected.filter(id => !data.some(target => target.id === id)) : []

  function toggle(id: string, active: boolean) {
    onChange(active ? [...selected, id] : selected.filter(other => other !== id))
  }

  return (
    <section aria-labelledby="target-heading" className="stack">
      <div>
        <div className="row">
          <h2 id="target-heading">Authorized targets</h2>
          {data && data.length > 0 && (
            <span className="muted" aria-live="polite">{selected.length - missing.length} of {data.length} selected</span>
          )}
        </div>
        <p className="muted">Select hosts for test runs. Leave all unchecked to plan without running tests.</p>
      </div>
      {loading && <p role="status">Loading targets…</p>}
      {error && (
        <div className="error" role="alert">
          <p>Targets unavailable. {error}</p>
          {selected.length > 0 && <p>Current selection · {selected.join(', ')}</p>}
          <button type="button" onClick={reload}>Retry</button>
        </div>
      )}
      {data?.length === 0 && <p>No hosts configured.</p>}
      {data && (
        <div>
          {data.map(target => (
            <label className="project-target" key={target.id}>
              <input
                type="checkbox"
                aria-label={target.id}
                checked={selected.includes(target.id)}
                onChange={event => toggle(target.id, event.target.checked)}
              />
              <span>
                <strong>{target.id}</strong>
                <span className="muted">Build · {target.build || 'Unspecified'}</span>
              </span>
              <span>
                <span>{target.runners.join(' · ') || 'No runners'}</span>
                {target.capabilities.length > 0 && <span className="muted">Capabilities · {target.capabilities.join(', ')}</span>}
                {target.resources.length > 0 && <span className="muted">Resources · {target.resources.join(', ')}</span>}
              </span>
            </label>
          ))}
          {missing.map(id => (
            <label className="project-target" key={id}>
              <input type="checkbox" aria-label={id} checked onChange={() => toggle(id, false)} />
              <strong>{id}</strong>
              <span>Unavailable. Clear to remove this target.</span>
            </label>
          ))}
        </div>
      )}
    </section>
  )
}
