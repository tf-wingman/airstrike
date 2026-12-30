import { useState } from 'react'
import { Pencil, Plus, Trash2 } from 'lucide-react'
import type { MatrixProfile } from '../../generated'
import { Button, Field, IconButton, Search } from '../../ui'
import { count, search, usePage } from '../resources/shared'
import { Filters } from './Editor'
import type { Draft } from './MatrixEditorColumns'

// These conditions describe product support. Narrowing a dimension in the
// editor must never remove values from the underlying compatibility rules.
export function MatrixProfiles({
  draft: { matrix, catalog },
  change,
}: {
  draft: Draft
  change: (profiles: MatrixProfile[], regenerate: boolean) => void
}) {
  const profiles = matrix.profiles ?? []
  const [query, setQuery] = useState('')
  const [index, setIndex] = useState<number>()
  const editing = index === undefined ? undefined : profiles[index]
  const axes = new Map(catalog.dimensions.map((axis) => [axis.key, axis]))
  const dimensions = matrix.dimensions.map((key) => axes.get(key)!)
  const rows = profiles.map(({ name, when }, i) => ({
    i,
    name: name || 'Profile ' + (i + 1),
    description: Object.entries(when)
      .map(([axis, values]) => (axes.get(axis)?.name || axis) + ' = ' + values.join(', '))
      .join(' · '),
  }))
  const page = usePage(
    rows.filter((r) => search(query, r.name, r.description)),
    'Profiles',
    5,
    query,
  )
  if (!dimensions.length && !profiles.length) return null

  function update(profile: MatrixProfile, rebuild: boolean) {
    change(
      profiles.map((item, i) => (i === index ? profile : item)),
      rebuild,
    )
  }
  return (
    <details className="matrix-profiles">
      <summary>
        Supported combinations{' '}
        <span className="muted small-text">
          {profiles.length ? count(profiles.length, 'profile') : 'All combinations'}
        </span>
      </summary>
      <div className="stack">
        <p className="muted small-text">
          {profiles.length
            ? 'A row must match every condition in at least one profile. Shared invalid rules still apply.'
            : 'All combinations are available unless a shared rule marks them invalid. Add a profile to limit this matrix.'}
        </p>
        {editing ? (
          <>
            <Field
              label="Profile name"
              hint="Choose at least one value. Unfiltered parameters allow all values."
            >
              <input
                autoFocus
                value={editing.name}
                onChange={(e) => update({ ...editing, name: e.target.value }, false)}
              />
            </Field>
            <Filters
              definition={{ ...catalog, dimensions }}
              value={editing.when}
              onChange={(when) => update({ ...editing, when }, true)}
            />
            <div className="toolbar">
              <Button
                small
                onClick={() => setIndex(undefined)}
                disabled={!Object.keys(editing.when).length}
              >
                Done
              </Button>
              <Button
                small
                icon={Trash2}
                variant="quiet"
                onClick={() => {
                  change(
                    profiles.filter((_, i) => i !== index),
                    true,
                  )
                  setIndex(undefined)
                }}
              >
                {profiles.length === 1
                  ? 'Remove profile and allow all combinations'
                  : 'Remove profile'}
              </Button>
            </div>
          </>
        ) : (
          <>
            {profiles.length > 5 && (
              <Search
                label="Search profiles"
                value={query}
                onChange={setQuery}
                placeholder="Search profiles…"
              />
            )}
            {page.visible.map(({ i, name, description }) => (
              <div className="matrix-profile-row" key={i}>
                <div>
                  <strong>{name}</strong>
                  <p className="small-text muted">{description}</p>
                </div>
                <IconButton
                  small
                  icon={Pencil}
                  label={'Edit profile ' + name}
                  onClick={() => setIndex(i)}
                />
              </div>
            ))}
            {profiles.length > 0 && !page.visible.length && (
              <span className="muted">No matching profiles</span>
            )}
            {page.controls}
            <div>
              <Button
                small
                icon={Plus}
                disabled={profiles.length >= 1024 || !dimensions.length}
                onClick={() => {
                  setQuery('')
                  setIndex(profiles.length)
                  change([...profiles, { name: '', when: {} }], true)
                }}
              >
                Add profile
              </Button>
            </div>
          </>
        )}
      </div>
    </details>
  )
}
