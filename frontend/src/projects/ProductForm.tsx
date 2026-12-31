import { useEffect, useRef, useState, type FormEvent } from 'react'
import { Plus, X } from 'lucide-react'
import { api, message } from '../api'
import type { Product, ProjectsProps, Settings } from '../types'
import { TargetPicker } from './TargetPicker'
import './form.css'

type Input = Settings['inputs'][number]

const limits: [keyof Settings['budget'], string, number, number][] = [
  ['max_cases', 'Cases', 1, 100000],
  ['max_agent_turns', 'Agent turns', 1, 100000],
  ['parallel', 'Parallel runners', 1, 32],
  ['timeout_secs', 'Run limit (seconds)', 1, 31536000],
  ['runner_secs', 'Runner limit (seconds)', 1, 31536000],
  ['max_bytes', 'Bytes per output file', 1024, 67108864],
]

function settings(product?: Product): Settings {
  if (product) {
    const { id, head, source_revision, updated_at, ...fields } = product
    return fields
  }
  return {
    name: '', source: '', tests: '', inputs: [], include: [], exclude: [], notes: '',
    inspect_tests: false, targets: [],
    budget: {
      max_cases: 100, max_agent_turns: 100, parallel: 2,
      timeout_secs: 3600, runner_secs: 300, max_bytes: 4194304,
    },
  }
}

function prepare(draft: Settings): Settings {
  const name = draft.name.trim()
  const source = draft.source.trim()
  const tests = draft.tests.trim()
  const inputs = draft.inputs.map(input => ({ ...input, location: input.location.trim() }))
  if (!name) throw new Error('Enter a product name.')
  if (!source && !inputs.length) throw new Error('Enter a source checkout or add a product input.')
  if (inputs.some(input => !input.location)) throw new Error('Enter a location for each input.')
  if (!tests.startsWith('/') || (source && !source.startsWith('/'))) {
    throw new Error('Use absolute repository paths on the AirStrike server.')
  }
  if (source === tests) throw new Error('Select a separate repository for the tests.')
  const paths = (lines: string[]) => source ? lines.map(line => line.trim()).filter(Boolean) : []
  return {
    ...draft, name, source, tests, inputs,
    include: paths(draft.include), exclude: paths(draft.exclude),
    inspect_tests: Boolean(source && draft.inspect_tests),
  }
}

type FormProps = ProjectsProps & { product?: Product }

export function ProductForm({ product, products, setContext, navigate, selectProduct, refresh }: FormProps) {
  const [initial] = useState(() => settings(product))
  const [draft, setDraft] = useState(initial)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const addInput = useRef<HTMLButtonElement>(null)
  const hasSource = !!draft.source.trim()
  const dirty = JSON.stringify(initial) !== JSON.stringify(draft)

  useEffect(() => setContext({ dirty }), [setContext, dirty])

  function edit(fields: Partial<Settings>) {
    setDraft({ ...draft, ...fields })
    setError('')
  }

  function editInput(index: number, fields: Partial<Input>) {
    edit({ inputs: draft.inputs.map((item, i) => i === index ? { ...item, ...fields } : item) })
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (saving) return
    const form = event.currentTarget
    setSaving(true)
    setError('')
    try {
      const body = prepare(draft)
      const saved = product
        ? await api.put<Product>('/api/projects/' + encodeURIComponent(product.id), body)
        : await api.post<Product>('/api/projects', body)
      refresh()
      if (!form.isConnected) return
      setContext({ dirty: false })
      selectProduct(saved)
    } catch (cause) {
      setError(message(cause))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1>{product ? 'Product settings' : products.length ? 'Add product' : 'Add your first product'}</h1>
          <p className="muted">{product
            ? 'Repository paths are fixed. Changes apply to future work.'
            : 'Use absolute paths on the AirStrike server. You cannot change them after registration.'}</p>
        </div>
      </header>
      <form className="product-form" onSubmit={save}>
        {product && (!product.head || (product.source && !product.source_revision)) && (
          <div className="error row" role="alert">
            <span>
              {!product.head && 'Test repository unavailable. '}
              {product.source && !product.source_revision && 'Source revision unavailable. '}
              Check access to the configured paths.
            </span>
            <button type="button" className="small" disabled={saving} onClick={refresh}>Refresh status</button>
          </div>
        )}
        <fieldset disabled={saving}>
          <section className="stack">
            <label className="field">
              Product name
              <input required value={draft.name} onChange={event => edit({ name: event.target.value })} />
            </label>
            <div className="product-columns">
              <div className="field">
                <label htmlFor="source">Source checkout</label>
                <input id="source" aria-describedby="source-note" className="mono" readOnly={!!product} value={draft.source} spellCheck={false}
                  placeholder={product ? 'No checkout' : '/path/to/source'}
                  onChange={event => edit({ source: event.target.value })} />
                <span id="source-note" className="muted">Read-only Git directory. Optional with other inputs.</span>
              </div>
              <div className="field">
                <label htmlFor="tests">Test repository</label>
                <input id="tests" aria-describedby="tests-note" required className="mono" readOnly={!!product} value={draft.tests}
                  spellCheck={false} placeholder="/path/to/tests"
                  onChange={event => edit({ tests: event.target.value })} />
                <span id="tests-note" className="muted">Separate Git directory. AirStrike can create it.</span>
              </div>
            </div>
          </section>

          <section className="stack">
            <div className="product-input-heading row">
              <div>
                <h2>Product inputs</h2>
                <p className="muted">Add an app, service, package or document. Omit credentials.</p>
              </div>
              <button type="button" ref={addInput} onClick={() => edit({
                inputs: [...draft.inputs, { kind: 'service', location: '', description: '' }],
              })}>
                <Plus aria-hidden="true" /> Add input
              </button>
            </div>
            {draft.inputs.map((item, i) => (
              <div className="product-input" key={i}>
                <label className="field">
                  Input type
                  <select value={item.kind} autoFocus={i >= initial.inputs.length}
                    onChange={event => editInput(i, { kind: event.target.value as Input['kind'] })}>
                    <option value="service">Service</option>
                    <option value="application">Application</option>
                    <option value="package">Package</option>
                    <option value="documentation">Documentation</option>
                  </select>
                </label>
                <label className="field">
                  Location
                  <input required value={item.location} spellCheck={false}
                    onChange={event => editInput(i, { location: event.target.value })} />
                </label>
                <label className="field">
                  Description
                  <input value={item.description} onChange={event => editInput(i, { description: event.target.value })} />
                </label>
                <button className="icon-button" type="button" aria-label={'Remove input ' + (i + 1)}
                  onClick={() => {
                    edit({ inputs: draft.inputs.filter((_, j) => j !== i) })
                    addInput.current?.focus()
                  }}>
                  <X aria-hidden="true" />
                </button>
              </div>
            ))}
          </section>

          <section className="stack">
            <div>
              <h2>Scope</h2>
              {hasSource && <p className="muted">Enter one relative path per line. An empty include list permits all paths except exclusions.</p>}
            </div>
            {hasSource && (
              <>
                <div className="product-columns">
                  <label className="field">
                    Include paths
                    <textarea className="mono" spellCheck={false} value={draft.include.join('\n')}
                      onChange={event => edit({ include: event.target.value.split('\n') })} />
                  </label>
                  <label className="field">
                    Exclude paths
                    <textarea className="mono" spellCheck={false} value={draft.exclude.join('\n')}
                      onChange={event => edit({ exclude: event.target.value.split('\n') })} />
                  </label>
                </div>
                <label className="row">
                  <input type="checkbox" checked={draft.inspect_tests}
                    onChange={event => edit({ inspect_tests: event.target.checked })} />
                  Allow a separate review of existing tests
                </label>
              </>
            )}
            <label className="field">
              Instructions and constraints
              <textarea value={draft.notes} onChange={event => edit({ notes: event.target.value })} />
            </label>
          </section>

          <TargetPicker selected={draft.targets} onChange={targets => edit({ targets })} />

          <section className="stack">
            <h2>Budget and run limits</h2>
            <div className="product-limits">
              {limits.map(([field, title, min, max]) => (
                <label key={field} className="field">
                  {title}
                  <input type="number" required min={min} max={max} value={draft.budget[field] || ''}
                    onChange={event => edit({ budget: { ...draft.budget, [field]: Number(event.target.value) } })} />
                </label>
              ))}
            </div>
          </section>
        </fieldset>

        <footer>
          {error && <p role="alert" className="error">Product not saved. {error}</p>}
          <div className="actions">
            <button className="primary" disabled={saving || (!!product && !dirty)}>
              {saving ? 'Saving…' : product ? 'Save changes' : 'Add product'}
            </button>
            {products.length > 0 && <button type="button" disabled={saving} onClick={() => navigate('projects')}>Cancel</button>}
            {dirty && <span role="status" className="muted">Unsaved changes</span>}
          </div>
        </footer>
      </form>
    </div>
  )
}
