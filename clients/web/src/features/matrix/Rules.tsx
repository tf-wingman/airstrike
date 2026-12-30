import { useState } from 'react'
import { Pencil, Plus } from 'lucide-react'
import type { Definition, Filters } from '../../generated'
import { Button, Empty, IconButton, Search, humanize } from '../../ui'
import { useWorkspace } from '../../workspace'
import { count, search } from '../resources/shared'
import { newBehavior, requiresCheck, sections } from './declarations'
import { expected, type RuleEdit } from './RuleEditor'
import type { Selection } from './projection'

export const ruleHints = {
  actions: 'Describe the operations a test case can perform and their preconditions.',
  behaviors: 'Define the outcome of an operation and the assertion that verifies it.',
  dimensions: 'Define the possible values of each parameter.',
  exclusions: 'Identify combinations to skip or mark as invalid and record why.',
}

export function filterText(filters: Filters) {
  return (
    Object.entries(filters)
      .map(([key, values]) => key + ' = ' + values.join(' or '))
      .join(' · ') || 'All configurations'
  )
}

function rowsFor(section: RuleEdit['section'], definition: Definition): RuleEdit[] {
  switch (section) {
    case 'actions':
      return definition.actions.map((value) => ({ section, value }))
    case 'behaviors':
      return definition.behaviors.map((value) => ({ section, value }))
    case 'dimensions':
      return definition.dimensions.map((value) => ({ section, value }))
    case 'exclusions':
      return definition.exclusions.map((value) => ({ section, value }))
  }
}

export function Rules({
  section,
  definition,
  edit,
  inspect,
  editable,
}: {
  section: RuleEdit['section']
  definition: Definition
  edit: (request: RuleEdit) => void
  inspect: (selection: Selection) => void
  editable: boolean
}) {
  const { navigate } = useWorkspace()
  const [query, setQuery] = useState('')
  const [limit, setLimit] = useState(50)
  const actions = new Map(definition.actions.map((item) => [item.key, item.name]))
  const counts = new Map<string, number>()
  for (const behavior of definition.behaviors)
    counts.set(behavior.action, (counts.get(behavior.action) ?? 0) + 1)
  const rows = rowsFor(section, definition).filter(
    ({ value }) => !query.trim() || search(query, JSON.stringify(value)),
  )
  const plural = sections[section] + 's'
  const caption = humanize(plural)
  return (
    <div className="inventory-view">
      <div className="toolbar">
        <Search
          value={query}
          placeholder={'Filter ' + plural + '…'}
          onChange={(q) => {
            setQuery(q)
            setLimit(50)
          }}
        />
        <span className="muted small-text">
          {rows.length} of {definition[section].length}
        </span>
      </div>
      {!rows.length ? (
        <Empty
          title={`No matching ${plural}`}
          action={<Button onClick={() => setQuery('')}>Clear filters</Button>}
        />
      ) : (
        <>
          <div className="table-wrap inventory-adaptive">
            <table aria-label={caption}>
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col" className="inventory-secondary">
                    {section === 'dimensions'
                      ? 'Values'
                      : section === 'behaviors'
                        ? 'Expectation'
                        : section === 'actions'
                          ? 'Precondition'
                          : 'Reason'}
                  </th>
                  <th scope="col" className="inventory-secondary">
                    {section === 'dimensions'
                      ? 'Size'
                      : section === 'actions'
                        ? 'Coverage'
                        : 'Scope'}
                  </th>
                  <th scope="col">
                    <span className="sr-only">Actions</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {rows.slice(0, limit).map((request) => {
                  const { value } = request
                  const name = 'name' in value ? value.name || value.key : value.key
                  const detail = (
                    <>
                      {'values' in value && value.values.join(' · ')}
                      {'reason' in value && value.reason}
                      {'precondition' in value && (value.precondition || '—')}
                      {'check' in value && (
                        <>
                          {humanize(value.expectation)}
                          {value.critical && ' · Critical'}
                          {requiresCheck(value) && (
                            <span className="inventory-caption">{expected(value)}</span>
                          )}
                        </>
                      )}
                    </>
                  )
                  const scope =
                    'values' in value
                      ? count(value.values.length, 'value')
                      : 'when' in value
                        ? filterText(value.when)
                        : count(counts.get(value.key) ?? 0, sections.behaviors)
                  const selection =
                    request.section === 'actions'
                      ? { action: value.key }
                      : request.section === 'behaviors'
                        ? { behavior: value.key }
                        : null
                  return (
                    <tr key={value.key}>
                      <td className="inventory-name">
                        {selection ? (
                          <button className="inventory-link" onClick={() => inspect(selection)}>
                            {name}
                          </button>
                        ) : (
                          name
                        )}
                        {'action' in value && (
                          <span className="inventory-caption">{actions.get(value.action)}</span>
                        )}
                        {'origin' in value && (
                          <span className="inventory-caption">
                            {humanize(value.origin ?? 'manual')}
                            {'source' in value && value.source && ' · ' + value.source}
                          </span>
                        )}
                        {'invalid' in value && (
                          <span className="inventory-caption">
                            {value.invalid ? 'Invalid combination' : 'Excluded'}
                          </span>
                        )}
                        {'description' in value && value.description && (
                          <span className="inventory-caption">{value.description}</span>
                        )}
                        <span className="inventory-compact inventory-caption">{detail}</span>
                        <span className="inventory-compact inventory-caption">{scope}</span>
                      </td>
                      <td className="inventory-secondary">{detail}</td>
                      <td className="inventory-secondary">{scope}</td>
                      <td>
                        {editable && (
                          <div className="row inventory-row-actions">
                            {request.section === 'actions' && (
                              <Button
                                small
                                icon={Plus}
                                onClick={() =>
                                  edit({
                                    section: 'behaviors',
                                    value: newBehavior(value.key),
                                    creating: true,
                                  })
                                }
                              >
                                Expected behavior
                              </Button>
                            )}
                            {request.section === 'behaviors' && requiresCheck(request.value) && (
                              <Button
                                small
                                icon={Plus}
                                onClick={() => navigate('cases', '~new', value.key)}
                              >
                                Test case
                              </Button>
                            )}
                            <IconButton
                              small
                              icon={Pencil}
                              label={'Edit ' + name}
                              onClick={() => edit(request)}
                            />
                          </div>
                        )}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
          {rows.length > limit && (
            <Button small onClick={() => setLimit(limit + 50)}>
              Show more {plural}
            </Button>
          )}
        </>
      )}
    </div>
  )
}
