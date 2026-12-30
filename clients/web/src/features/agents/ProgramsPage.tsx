import { useState } from 'react'
import { Copy, CornerDownRight, LockKeyhole, Pencil, Plus, RotateCcw, Workflow } from 'lucide-react'
import type { Definition, Program, ProgramRole } from '../../generated'
import { pages } from '../../routes'
import {
  Button,
  Drawer,
  Empty,
  Field,
  Notice,
  PageHeader,
  Search,
  Status,
  humanize,
  timestamp,
} from '../../ui'
import { useWorkspace } from '../../workspace'
import { AskInChat } from './AskInChat'
import { extension, newProgram, replacedBy, type Extension } from './definitions'
import { editRestriction, RevisionDiff, RevisionEditor } from './Revisions'
import { ProgramFields, validateProgram } from './ProgramFields'
import { RolePicker } from './RolePicker'
import { useRead } from './useRead'

interface Row {
  role: ProgramRole
  program?: Program
}

interface Edit {
  role: Extension
  initial: Program
  creating: boolean
  title: string
}

const impact: Record<Program['kind'], string> = {
  collector: 'Collection settings affect available evidence. Core receipts are retained.',
  parser:
    'Parsing changes observations used for verdicts. Assign this parser in the case steps that need it.',
  renderer: 'Report templates change presentation only. Recorded verdicts stay intact.',
  recovery: 'Recovery procedures stay within the permissions granted to the controller.',
}

function owner({ role, program }: Row) {
  if (program || role.ownership === 'target') return 'Target'
  return role.ownership === 'default' ? 'Shipped default' : 'AirStrike core'
}

function origin(program: Program) {
  return humanize(program.origin ?? 'manual')
}

function becomesManual(program: Program) {
  return program.origin === 'inferred' || program.origin === 'approved'
}

function usage({ role, program }: Row, definition: Definition) {
  if (program) return program.active ? <Status status="enabled" label="Active" /> : 'Inactive'
  if (role.kind === 'script') return 'Case definitions'
  if (role.kind === 'parser') return 'Per step'
  if (role.ownership === 'core')
    return (
      <span className="row muted">
        <LockKeyhole size={14} aria-hidden /> Locked
      </span>
    )
  const active = definition.programs.find((p) => p.kind === role.kind && p.active)
  if (role.ownership === 'target') return active ? active.name : 'No binding'
  return active ? 'Available' : 'Default'
}

function PriorVersion({
  program,
  restore,
}: {
  program: Program
  restore: (p: Program, n: number) => void
}) {
  const { api, revision, target, canWrite, stale } = useWorkspace()
  const [n, setN] = useState('')
  const revisions = useRead(target.id, (signal) => api.revisions(signal), revision)
  const previous = useRead(n && target.id + '/' + n, (signal) => api.revision(Number(n), signal))
  const prior = previous.data?.programs.find(
    (p) => p.key === program.key && p.kind === program.kind && p.parent === program.parent,
  )
  const older = revisions.data?.filter((r) => r.revision < revision)
  return (
    <div className="agents-compact">
      {revisions.error && (
        <Notice tone="danger">
          {revisions.error}{' '}
          <Button small onClick={revisions.reload}>
            Retry
          </Button>
        </Notice>
      )}
      <Field label="Compare with Target revision">
        <select disabled={!older?.length} value={n} onChange={(e) => setN(e.target.value)}>
          <option value="">
            {revisions.loading
              ? 'Loading revisions…'
              : older?.length
                ? 'Select a revision'
                : 'No earlier revisions'}
          </option>
          {older?.map((r) => (
            <option value={r.revision} key={r.revision}>
              r{r.revision} · {r.reason} · {timestamp(r.created_at)}
            </option>
          ))}
        </select>
      </Field>
      {previous.loading && <span className="muted">Loading previous version…</span>}
      {previous.error && (
        <Notice tone="danger">
          {previous.error}{' '}
          <Button small onClick={previous.reload}>
            Retry
          </Button>
        </Notice>
      )}
      {previous.data && !prior && (
        <span className="muted">This revision has no matching Program.</span>
      )}
      {prior && (
        <>
          <p className="muted">
            {prior.name} · {origin(prior)} · {prior.active ? 'Active' : 'Inactive'} in revision {n}
          </p>
          <RevisionDiff before={prior.content} after={program.content} />
          <div>
            <Button
              small
              icon={RotateCcw}
              disabled={!canWrite || !!previous.error || previous.loading}
              title={editRestriction(canWrite, stale)}
              onClick={() => restore(prior, Number(n))}
            >
              Review restore
            </Button>
          </div>
        </>
      )}
    </div>
  )
}

function ProgramDetails({ row, start }: { row: Row; start: (edit: Edit) => void }) {
  const { role, program } = row
  const {
    snapshot: { definition },
    revision,
    canWrite,
    isOwner,
    stale,
    navigate,
  } = useWorkspace()
  const content = program?.content ?? role.content
  const affected =
    role.kind === 'parser'
      ? definition.cases.filter((c) =>
          c.steps.some((step) =>
            program ? step.parser === program.key : !step.parser || step.parser === role.key,
          ),
        )
      : []
  const restriction = editRestriction(canWrite, stale)
  const coordinator = definition.agents.find((a) => a.role === 'coordinator' && !a.disabled)
  const close = () => navigate('programs')
  return (
    <Drawer
      title={program?.name ?? role.name}
      description={owner(row) + ' · ' + (program?.key ?? role.key)}
      onClose={close}
      footer={
        extension(role) ? (
          <>
            <Button
              icon={program || role.ownership === 'default' ? Copy : Plus}
              variant={program ? 'default' : 'primary'}
              disabled={!canWrite}
              title={restriction}
              onClick={() => start(create(role, definition, program))}
            >
              {program || role.ownership === 'default' ? 'Clone into this Target' : 'New procedure'}
            </Button>
            {program && (
              <Button
                icon={Pencil}
                variant="primary"
                disabled={!canWrite}
                title={restriction}
                onClick={() =>
                  start({ role, initial: program, title: 'Edit Program', creating: false })
                }
              >
                Edit Program
              </Button>
            )}
          </>
        ) : role.kind === 'script' ? (
          <Button onClick={() => navigate('cases')}>View cases</Button>
        ) : undefined
      }
    >
      <div className="stack agents-inspector">
        <p>{role.description}</p>
        <dl className="agents-meta">
          <dt>Role</dt>
          <dd>{role.name}</dd>
          <dt>Invoked by</dt>
          <dd>{role.caller || 'Unspecified'}</dd>
          <dt>Binding</dt>
          <dd>{usage(row, definition)}</dd>
          {program && (
            <>
              <dt>Snapshot</dt>
              <dd>Target revision {revision}</dd>
              <dt>Origin</dt>
              <dd>{origin(program)}</dd>
              <dt>Parent</dt>
              <dd>
                <button
                  type="button"
                  className="agents-inline"
                  onClick={() =>
                    navigate(
                      'programs',
                      role.key,
                      program.parent && program.parent !== role.key ? program.parent : undefined,
                    )
                  }
                >
                  {program.parent || role.key}
                </button>
              </dd>
            </>
          )}
          <dt>Role digest</dt>
          <dd>
            <code>{role.digest || 'Unreported'}</code>
          </dd>
        </dl>
        {role.ownership === 'core' && (
          <Notice>AirStrike maintains this Program through code releases.</Notice>
        )}
        {extension(role) && <Notice>{impact[role.kind]}</Notice>}
        <AskInChat
          small
          focus={{
            page: 'programs',
            kind: program ? 'program' : 'program_role',
            key: program?.key ?? role.key,
            enabled: program?.active,
          }}
          close={close}
        />
        {program?.origin === 'inferred' && !program.active && (
          <Notice>
            A Target owner can approve this draft in Coordinator chat. Approval leaves it inactive.
            {isOwner && canWrite && (
              <div className="toolbar">
                <code>
                  /approve program {program.key} @{revision}
                </code>
                {coordinator ? (
                  <Button
                    small
                    onClick={() => {
                      close()
                      navigate(
                        'chat',
                        coordinator.key,
                        '~approve-program~' + program.key + '~' + revision,
                      )
                    }}
                  >
                    Review in Chat
                  </Button>
                ) : (
                  <Button small onClick={() => navigate('agents')}>
                    Set up Coordinator
                  </Button>
                )}
              </div>
            )}
          </Notice>
        )}
        {role.kind === 'parser' && (
          <div className="agents-compact">
            <h3>Linked cases · {affected.length}</h3>
            {affected.map((c) => (
              <button
                className="agents-inline"
                key={c.key}
                type="button"
                onClick={() => navigate('cases', c.key)}
              >
                {c.name}
              </button>
            ))}
          </div>
        )}
        {content && (
          <div className="agents-compact">
            <h3>{role.ownership === 'core' ? 'Contract' : 'Content'}</h3>
            <pre className="agents-code">{content}</pre>
          </div>
        )}
        {program && extension(role) && (
          <>
            {role.content && (
              <details>
                <summary>Compare with current {role.name}</summary>
                <RevisionDiff before={role.content} after={program.content} />
              </details>
            )}
            <PriorVersion
              program={program}
              restore={(prior, n) =>
                start({
                  role,
                  initial: { ...program, name: prior.name, content: prior.content },
                  creating: false,
                  title: 'Restore from revision ' + n,
                })
              }
            />
          </>
        )}
      </div>
    </Drawer>
  )
}

function create(role: Extension, definition: Definition, source?: Program): Edit {
  const initial = newProgram(role, definition.programs, source)
  if (!source && role.ownership === 'target') initial.name = role.name
  return {
    role,
    initial,
    creating: true,
    title: !source && role.ownership === 'target' ? 'New procedure' : 'Clone Program',
  }
}

function ProgramEditor({ edit, close }: { edit: Edit; close: () => void }) {
  return (
    <RevisionEditor {...edit} validate={validateProgram} onClose={close}>
      {(draft, patch, base) => {
        const replaces = base.programs.filter((p) => replacedBy(draft, p))
        const promoted = replaces.filter(becomesManual)
        const previous = base.programs.find((p) => p.key === draft.key)
        const linked =
          draft.kind === 'parser'
            ? base.cases.filter((c) => c.steps.some((s) => s.parser === draft.key))
            : []
        return (
          <>
            {edit.creating ? (
              <p className="small-text muted">
                This Program derives from <code>{draft.parent}</code> and starts as Manual.
              </p>
            ) : becomesManual(draft) ? (
              <Notice>
                This Program is {origin(draft)}. Saving a direct change, including a change to its
                binding, makes it Manual.
              </Notice>
            ) : null}
            <ProgramFields program={draft} base={base} onChange={(content) => patch({ content })} />
            <p className="small-text muted">{impact[draft.kind]}</p>
            <label className="row agents-check">
              <input
                type="checkbox"
                checked={draft.active}
                onChange={(e) => patch({ active: e.target.checked })}
              />
              Activate for future plans
            </label>
            {!!replaces.length && (
              <Notice tone="warning">
                Activation will replace {replaces.map((p) => p.name).join(', ')}.
                {!!promoted.length &&
                  ' This also makes ' + promoted.map((p) => p.name).join(', ') + ' Manual.'}
              </Notice>
            )}
            {!!linked.length && (
              <Notice tone={!draft.active ? 'warning' : 'info'}>
                Used in {linked.map((c) => c.name).join(', ')}. Reassign these steps before
                deactivating the parser.
              </Notice>
            )}
            {previous?.active && !draft.active && (
              <Notice tone="warning">
                This revision will deactivate {previous.name}. Frozen runs retain their settings.
              </Notice>
            )}
            {draft.content !== edit.initial.content && (
              <RevisionDiff before={edit.initial.content} after={draft.content} />
            )}
          </>
        )
      }}
    </RevisionEditor>
  )
}

export function ProgramsPage() {
  const { target } = useWorkspace()
  return <Programs key={target.id} />
}

function Programs() {
  const {
    snapshot: { definition },
    catalog,
    route,
    canWrite,
    stale,
    revision,
    navigate,
  } = useWorkspace()
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState('')
  const [picker, setPicker] = useState(false)
  const [editing, setEditing] = useState<Edit>()
  const roles = catalog.roles.filter((r) => r.ownership !== 'agent')
  const choices = roles.filter(extension)
  const rows: Row[] = roles
    .sort((a, b) => Number(a.ownership === 'core') - Number(b.ownership === 'core'))
    .flatMap((role) => [
      { role },
      ...definition.programs
        .filter((p) => p.kind === role.kind)
        .map((program) => ({ role, program })),
    ])
  const shown = rows.filter((row) => {
    const { role, program } = row
    return (
      (!filter || filter === owner(row)) &&
      [
        role.name,
        role.key,
        role.caller,
        role.description,
        program?.name,
        program?.key,
        program && origin(program),
      ]
        .join(' ')
        .toLowerCase()
        .includes(query.trim().toLowerCase())
    )
  })
  const selected = rows.find(
    ({ role, program }) => role.key === route.id && program?.key === route.sub,
  )
  const restriction = editRestriction(canWrite, stale)
  return (
    <>
      <PageHeader
        title={pages.programs}
        description={
          roles.length +
          (roles.length === 1 ? ' deterministic role · ' : ' deterministic roles · ') +
          definition.programs.length +
          (definition.programs.length === 1 ? ' Target implementation' : ' Target implementations')
        }
        actions={
          <Button
            icon={Plus}
            variant="primary"
            disabled={!choices.length || !canWrite}
            title={restriction || (!choices.length ? 'No editable roles available.' : undefined)}
            onClick={() => setPicker(true)}
          >
            New Program
          </Button>
        }
      />
      <div className="stack">
        <div className="toolbar">
          <Search value={query} onChange={setQuery} placeholder="Search Programs…" />
          <select
            aria-label="Program ownership"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          >
            <option value="">All owners</option>
            {['Target', 'Shipped default', 'AirStrike core'].map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        </div>
        {route.id && !selected && (
          <Notice tone="warning">
            This Program is unavailable.{' '}
            <button type="button" className="agents-inline" onClick={() => navigate('programs')}>
              Show catalog
            </button>
          </Notice>
        )}
        {shown.length ? (
          <div className="table-wrap">
            <table className="agents-table" aria-label="Program catalog">
              <thead>
                <tr>
                  <th>Program</th>
                  <th className="agents-extra">Owner</th>
                  <th>Binding</th>
                  <th className="agents-extra">Revision</th>
                  <th>
                    <span className="sr-only">Actions</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {shown.map((row) => {
                  const { role, program } = row
                  return (
                    <tr key={role.key + '/' + (program?.key ?? '')}>
                      <th scope="row">
                        <div className={program ? 'row agents-child' : undefined}>
                          {program && <CornerDownRight size={14} aria-hidden />}
                          <div>
                            <button
                              type="button"
                              className="agents-name"
                              onClick={() => navigate('programs', role.key, program?.key)}
                            >
                              {program?.name ?? role.name}
                            </button>
                            <div className="muted small-text agents-extra">
                              {program ? role.name : role.caller}
                            </div>
                            <div className="muted small-text agents-small">{owner(row)}</div>
                          </div>
                        </div>
                      </th>
                      <td className="agents-extra">{owner(row)}</td>
                      <td>
                        {usage(row, definition)}
                        {program && <div className="muted small-text">{origin(program)}</div>}
                      </td>
                      <td className="mono small-text muted agents-extra" title={role.digest}>
                        {program ? 'r' + revision : role.digest.slice(0, 8) || '—'}
                      </td>
                      <td>
                        {extension(role) ? (
                          program ? (
                            <Button
                              small
                              icon={Pencil}
                              disabled={!canWrite}
                              title={restriction}
                              onClick={() =>
                                setEditing({
                                  role,
                                  initial: program,
                                  creating: false,
                                  title: 'Edit Program',
                                })
                              }
                            >
                              Edit
                            </Button>
                          ) : (
                            <Button
                              small
                              icon={role.ownership === 'target' ? Plus : Copy}
                              disabled={!canWrite}
                              title={restriction}
                              onClick={() => setEditing(create(role, definition))}
                            >
                              {role.ownership === 'target' ? 'New' : 'Clone'}
                            </Button>
                          )
                        ) : (
                          role.kind === 'script' && (
                            <Button small onClick={() => navigate('cases')}>
                              View cases
                            </Button>
                          )
                        )}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <Empty
            icon={Workflow}
            title={rows.length ? 'No matching Programs' : 'Catalog unavailable'}
            description={
              rows.length
                ? 'Change the owner or search term.'
                : 'Reconnect to load the AirStrike catalog.'
            }
          />
        )}
      </div>
      {picker && (
        <RolePicker
          title="Choose a Program role"
          roles={choices}
          onClose={() => setPicker(false)}
          choose={(role) => {
            setPicker(false)
            setEditing(create(role, definition))
          }}
        />
      )}
      {selected && !editing && <ProgramDetails row={selected} start={setEditing} />}
      {editing && <ProgramEditor edit={editing} close={() => setEditing(undefined)} />}
    </>
  )
}
