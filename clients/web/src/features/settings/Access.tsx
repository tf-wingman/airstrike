import { useState } from 'react'
import { UserPlus } from 'lucide-react'
import type { Access, Member } from '../../generated'
import { uuid } from '../../routes'
import { Button, Dialog, Field, Notice, errorMessage, humanize } from '../../ui'
import { useWorkspace } from '../../workspace'
import { useRead } from '../agents/useRead'

const permissions = {
  viewer: 'Read definitions, run history, evidence and reports.',
  operator: 'Edit test definitions, use Agents and control runs.',
  owner: 'Manage the Target, inventory, approvals and membership as well as test execution.',
  remove: 'Revoke all access to this Target.',
} as const

type Choice = Access | 'remove'
type EditProps = {
  members: Member[]
  original?: Member
  blocked?: string
  close: () => void
}

function EditAccess({ members, original, blocked, close }: EditProps) {
  const { target, me, api, refresh, notice } = useWorkspace()
  const [principal, setPrincipal] = useState(original?.id ?? '')
  const [choice, setChoice] = useState<Choice>(original?.access ?? 'viewer')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const id = principal.trim().toLowerCase()
  const current = members.find((member) => member.id === id)
  const invalid = id && !uuid.test(id) ? 'Enter a principal UUID.' : ''
  const conflict = original
    ? original.access !== current?.access &&
      'Membership changed. Close this dialog and review the latest access.'
    : current && 'This person already has access. Edit their existing membership instead.'
  const lastOwner =
    current?.access === 'owner' &&
    members.filter((member) => member.access === 'owner').length === 1
  const restriction =
    blocked || conflict || (lastOwner && choice !== 'owner' && 'Add another owner first.')
  const disabled = !!(restriction || invalid || !id || original?.access === choice)
  const action = choice === 'remove' ? 'Remove access' : original ? 'Save access' : 'Add member'

  async function submit() {
    if (disabled || busy) return
    setBusy(true)
    setError('')
    try {
      await api.changeMembership(id, { access: choice === 'remove' ? null : choice })
    } catch (reason) {
      setError(errorMessage(reason))
      setBusy(false)
      return
    }
    close()
    notice(choice === 'remove' ? 'Member removed.' : 'Member access saved.')
    await refresh()
  }

  return (
    <Dialog
      title={original ? 'Edit access' : 'Add member'}
      description={target.name}
      onClose={close}
      busy={busy}
      footer={
        <>
          <Button disabled={busy} onClick={close}>
            Cancel
          </Button>
          <Button
            variant={choice === 'remove' ? 'danger' : 'primary'}
            busy={busy}
            disabled={disabled}
            form="settings-access"
            type="submit"
          >
            {action}
          </Button>
        </>
      }
    >
      <form
        className="stack"
        id="settings-access"
        onSubmit={(event) => {
          event.preventDefault()
          void submit()
        }}
      >
        {original ? (
          <div className="settings-member">
            <strong>{original.name}</strong>
            <code>{original.id}</code>
          </div>
        ) : (
          <Field
            label="Principal ID"
            hint="Ask the person for their AirStrike principal ID."
            error={invalid}
          >
            <input
              autoFocus
              value={principal}
              onChange={(e) => setPrincipal(e.target.value)}
              required
              autoComplete="off"
              spellCheck={false}
            />
          </Field>
        )}
        <Field label="Access level" hint={permissions[choice]}>
          <select value={choice} onChange={(e) => setChoice(e.target.value as Choice)}>
            <option value="viewer">Viewer</option>
            <option value="operator">Operator</option>
            <option value="owner">Owner</option>
            {original && <option value="remove">Remove access</option>}
          </select>
        </Field>
        {restriction ? (
          <Notice tone="warning">{restriction}</Notice>
        ) : (
          original?.id === me.id &&
          choice !== original.access && (
            <Notice tone="warning">
              You are changing your own access. Another owner would need to grant it back.
            </Notice>
          )
        )}
        {error && <Notice tone="danger">{error}</Notice>}
      </form>
    </Dialog>
  )
}

function Members() {
  const { api, target, me, stale, eventTick } = useWorkspace()
  const { data, error, loading, reload } = useRead(
    target.id,
    (signal) => api.members(signal),
    eventTick,
  )
  const [editing, setEditing] = useState<{ original?: Member }>()
  const blocked = stale
    ? 'Reconnect to manage access.'
    : target.archived
      ? 'Restore this Target to manage access.'
      : error || !data
        ? 'Refresh the member list to make changes.'
        : undefined

  return (
    <section className="settings-section stack">
      <div className="settings-heading">
        <h2>Members{data && !error && ` (${data.length})`}</h2>
        <Button
          icon={UserPlus}
          small
          onClick={() => setEditing({})}
          disabled={!!blocked}
          title={blocked}
        >
          Add member
        </Button>
      </div>
      {error ? (
        <Notice tone="danger">
          <div className="spread">
            {error}
            <Button small onClick={reload} busy={loading}>
              Retry
            </Button>
          </div>
        </Notice>
      ) : !data ? (
        <p role="status">Loading members…</p>
      ) : (
        <div className="table-wrap">
          <table aria-label="Target members">
            <thead>
              <tr>
                <th>Member</th>
                <th>Access</th>
                <th>
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {data.map((member) => (
                <tr key={member.id}>
                  <td className="settings-member">
                    <strong>
                      {member.name}
                      {member.id === me.id ? ' (you)' : ''}
                    </strong>
                    <code>{member.id}</code>
                  </td>
                  <td>{humanize(member.access)}</td>
                  <td className="settings-end">
                    <Button
                      small
                      disabled={!!blocked}
                      title={blocked}
                      aria-label={`Edit access for ${member.name}`}
                      onClick={() => setEditing({ original: member })}
                    >
                      Edit
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {editing && (
        <EditAccess
          members={data ?? []}
          original={editing.original}
          blocked={blocked}
          close={() => setEditing(undefined)}
        />
      )}
    </section>
  )
}

export function AccessSection() {
  const { me, target } = useWorkspace()
  return (
    <>
      <section className="settings-section">
        <h2>Your access</h2>
        <dl className="settings-data">
          <dt>Signed in as</dt>
          <dd>{me.name}</dd>
          <dt>Principal ID</dt>
          <dd className="mono">{me.id}</dd>
          <dt>Access level</dt>
          <dd>
            {humanize(target.access)} · {permissions[target.access]}
          </dd>
        </dl>
      </section>
      {target.access === 'owner' ? (
        <Members />
      ) : (
        <p className="muted">Only Target owners can review and manage other members.</p>
      )}
    </>
  )
}
