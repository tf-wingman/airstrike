import { ChevronRight } from 'lucide-react'
import type { ProgramRole } from '../../generated'
import { Dialog } from '../../ui'

export function RolePicker<T extends ProgramRole>({
  title,
  roles,
  choose,
  onClose,
}: {
  title: string
  roles: T[]
  choose: (role: T) => void
  onClose: () => void
}) {
  return (
    <Dialog title={title} onClose={onClose}>
      <div className="agents-roles">
        {roles.map((role) => (
          <button key={role.key} type="button" className="spread" onClick={() => choose(role)}>
            <span>
              <strong>{role.name}</strong>
              <span className="muted">{role.description}</span>
            </span>
            <ChevronRight size={16} aria-hidden />
          </button>
        ))}
      </div>
    </Dialog>
  )
}
